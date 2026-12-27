import CoreBindings
import Testing

@testable import OpenCrossKit

/// The one warning before everything of a program is gone.
@MainActor @Suite struct Deleting {
    private func opened(_ program: ProgramView, among programs: [ProgramView]? = nil) async -> (Fixture, Interface) {
        let fixture = await Fixture(Demo.library(programs ?? [program]))
        let interface = Interface(fixture.model)
        fixture.model.sheet = .delete(program)
        return (fixture, interface)
    }

    @Test func namesWhatGoesTheSavesFirst() async throws {
        let (fixture, interface) = await opened(Demo.rally)
        try await interface.control("Delete Ember Rally and Its Saves")
        let words = interface.words
        for text in ["Delete “Ember Rally”?", "This cannot be undone.", "If you still have the download, it stays."] { #expect(words.contains(text)) }
        let saves = try #require(words.range(of: "Saved games and settings")), game = try #require(words.range(of: "The game"))
        #expect(saves.lowerBound < game.lowerBound)
        #expect(words.contains("182\u{A0}MB"), "the total")
        #expect(!words.contains("Trash"))
        fixture.model.note = .init(text: Strings.Home.copied("Ember Rally"))
        try await interface.press("Delete Ember Rally and Its Saves")
        await eventually { fixture.model.program(Demo.rally.id) == nil && fixture.model.sheet == nil }
        #expect(fixture.core.calls.last == "remove \(Demo.rally.id)")
        #expect(fixture.desktop.actions.contains(.announce("Ember Rally was deleted")))
        #expect(fixture.model.note == nil, "nobody may be told now that the original is not needed")
    }

    @Test func nothingCanBeDeletedBeforeItIsKnownWhatGoes() async throws {
        let fixture = await Fixture(Demo.library([Demo.rally]))
        let interface = Interface(fixture.model)
        fixture.core.hold("beforeRemove")
        fixture.model.sheet = .delete(Demo.rally)
        try await interface.waitFor("the button") { interface.words.contains("Delete Ember Rally” (off)") }
        fixture.core.release("beforeRemove")
        try await interface.control("Delete Ember Rally and Its Saves")
    }

    /// What could not be looked at is not on the screen, so nobody can agree to it.
    @Test func aFailedLookIsSaidAndRepeated() async throws {
        let fixture = await Fixture(Demo.library(Demo.steam(games: 3)))
        fixture.core.refuse("beforeRemove", "internal")
        let interface = Interface(fixture.model)
        fixture.model.sheet = .delete(try #require(fixture.model.steam))
        try await interface.waitFor("the reason") { interface.words.contains(Strings.Delete.lookAgain) }
        #expect(interface.words.contains("Delete Steam and Its Games” (off)"))
        try await interface.press(Strings.Delete.lookAgain)
        try await interface.control("Delete Steam and Its 3 Games")
        #expect(interface.words.contains("Hollow Orchard, Low Orbit, Copper Moon"))
    }

    @Test func whatACopyLeavesOutIsSaid() async throws {
        let (_, interface) = await opened(Demo.program("caches", "Hollow Orchard"))
        try await interface.control(Strings.Delete.saveCopy)
        #expect(interface.words.contains("The copy will not have 12 files in Tools, Plugins"))
        #expect(interface.words.contains("2 more, which look like parts of a program."))
        let (_, other) = await opened(Demo.program("caches", "Viewer"))
        try await other.control("Delete Viewer")
        #expect(!other.words.contains(Strings.Help.title(of: .delete)), "there is nothing to keep")
        #expect(other.words.contains("None found. 12 files in Tools"))
    }

    @Test func aFolderThatCannotBeOpenedIsNamed() async throws {
        let (_, interface) = await opened(Demo.program("closed", "Textsmith"))
        try await interface.control("Delete Textsmith and Its Saves")
        #expect(interface.words.contains("This folder could not be opened, so there may be more than is listed here:"))
        #expect(interface.words.contains("OpenCross/Files/Textsmith/Documents"))
        try await interface.control(Strings.Delete.lookAgain)
    }

    @Test func everyFolderOfSteamIsNamed() async throws {
        let library = Demo.steam(games: 21)
        let (fixture, interface) = await opened(library[0], among: library)
        try await interface.control("Delete Steam and Its 21 Games")
        for words in [
            "/Volumes/Games/SteamLibrary", "“Backup.zip” and “Photos” in it stay.", "/Volumes/Games/Steam 2", Strings.Delete.nothingInItGoes,
            "/Volumes/Old Disk/Steam", Strings.Delete.away,
        ] {
            #expect(interface.words.contains(words))
        }
        #expect(Strings.Delete.inItStays(["a", "b", "c", "d"]) == "4 other items in this folder stay.")
        try await interface.press("Show SteamLibrary")
        await eventually { fixture.desktop.actions == [.reveal("/Volumes/Games/SteamLibrary")] }
    }

    @Test func documentsAreCountedAndShown() async throws {
        let office = Demo.program("office", "LibreOffice")
        let (fixture, interface) = await opened(office)
        try await interface.press("Show Documents, 12 documents")
        await eventually { fixture.desktop.actions == [.reveal(office.filesPath)] }
        #expect(fixture.model.sheet == .delete(office), "looking changes nothing")
    }

    @Test func steamNamesEveryGame() async throws {
        let library = Demo.steam(games: 9)
        let (_, interface) = await opened(library[0], among: library)
        try await interface.control("Delete Steam and Its 9 Games")
        #expect(library.dropFirst().allSatisfy { interface.words.contains($0.name) })
        #expect(interface.words.contains("Your Steam account is not affected."))
        #expect(interface.words.contains("To delete one game only, uninstall it in Steam."))
        #expect(interface.words.contains(Strings.Delete.saveCopy) && interface.words.contains(Strings.Delete.copyLacks))
        #expect(!interface.words.contains("the download"))
    }

    @Test func whatIsOpenOrSharedIsSaid() async throws {
        var rally = Demo.rally
        rally.state = .running
        rally.folders = [FolderView(letter: "M:", path: "/Users/you/Mods", writable: true)]
        let (_, interface) = await opened(rally)
        try await interface.control("Delete Ember Rally and Its Saves")
        #expect(interface.words.contains("“Ember Rally” is open and will be closed first."))
        #expect(interface.words.contains("So do the folders you share with it."))
    }

    @Test func aLongNameLeavesRoomForTheRest() {
        let program = Demo.program("long", String(repeating: "Lighthouse ", count: 9) + "Edition")
        let button = Strings.Delete.button(program, Demo.removeOffer(for: program, in: [program]))
        #expect(button.count < 55 && button.hasSuffix("Edition and Its Saves"))
    }

    // MARK: A copy of the saves

    @Test func aCopyIsMadeBeforehand() async throws {
        let (fixture, interface) = await opened(Demo.rally)
        fixture.desktop.folder = "/Users/you/Desktop"
        try await interface.press(Strings.Delete.saveCopy)
        try await interface.press(Strings.Common.show)
        #expect(fixture.core.calls.last == "saveCopy \(Demo.rally.id) /Users/you/Desktop")
        #expect(fixture.desktop.actions.last == .reveal("/Users/you/Desktop/Ember Rally Saves"))
        #expect(interface.words.contains("Copied to “Ember Rally Saves”"))
        #expect(interface.words.contains(Strings.Help.title(of: .delete)))
        #expect(fixture.model.program(Demo.rally.id) != nil, "nothing is deleted yet")
        try await interface.press("Delete Ember Rally and Its Saves")
        await eventually { fixture.model.library.programs.isEmpty }
    }

    /// It is written while the program runs, so the program stops first, and the person agrees to that.
    @Test func aCopyOfWhatIsOpenStopsItFirst() async throws {
        var rally = Demo.rally
        rally.state = .running
        let (fixture, _) = await opened(rally)
        fixture.desktop.folder = "/Users/you/Desktop"
        await fixture.model.copySaves(of: rally)
        let question = try #require(fixture.model.failure)
        #expect(fixture.model.buttons(for: question).map(\.action) == [.stopAndContinue, .dismiss])
        await fixture.model.answer(question, with: .stopAndContinue)
        #expect(fixture.core.calls.suffix(2) == ["stop \(rally.id)", "saveCopy \(rally.id) /Users/you/Desktop"])
        guard case .delete(_, .asked(copy: .some))? = fixture.model.sheet else { return #expect(Bool(false)) }
    }

    @Test func aCopyThatFailsIsToldAndDeletesNothing() async throws {
        let (fixture, interface) = await opened(Demo.rally)
        fixture.desktop.folder = "/Volumes/Full"
        fixture.core.refuse("saveCopy", "disk-full", actions: [.retry])
        try await interface.press(Strings.Delete.saveCopy)
        await eventually { fixture.model.failure?.message.code == "disk-full" }
        #expect(fixture.model.sheet == .delete(Demo.rally))
        #expect(!fixture.core.calls.contains { $0.hasPrefix("remove") })
    }

    @Test(arguments: [true, false]) func theCopyIsBroughtBack(onTheCard: Bool) async throws {
        let fixture = await Fixture(Demo.library([Demo.rally]))
        let interface = Interface(fixture.model)
        let copy = "/Users/you/Desktop/Ember Rally Saves"
        if onTheCard { await fixture.model.give([copy], to: Demo.rally) } else { fixture.model.add([copy]) }
        try await interface.press(Strings.Delete.bringBack)
        await eventually { fixture.core.calls.last == "bringSavesBack \(Demo.rally.id) \(copy)" }
        await eventually { fixture.model.note?.text == "The saves of Ember Rally are back. The ones before are in “Set Aside”." }
        #expect(!fixture.core.calls.contains { $0.hasPrefix("inspect") || $0.hasPrefix("dropOn") }, "it is nothing to install")
    }

    @Test func withoutItsProgramItSaysWhatToAdd() async throws {
        let fixture = await Fixture(Demo.library([Demo.notepad]))
        fixture.model.add(["/Users/you/Desktop/Ember Rally Saves"])
        await eventually { fixture.model.failure?.message.title == "Add “Ember Rally” first" }
        #expect(fixture.model.sheet == nil)
    }

    @Test func savesOfAnotherProgramAreNamed() async throws {
        let fixture = await Fixture(Demo.library([Demo.notepad]))
        let interface = Interface(fixture.model)
        await fixture.model.give(["/Users/you/Desktop/Ember Rally Saves"], to: Demo.notepad)
        try await interface.control(Strings.Delete.bringBack)
        #expect(interface.words.contains("These saves come from “Ember Rally”."))
    }
}
