import AppKit
import CoreBindings
import SwiftUI
import Testing

@testable import OpenCrossKit

/// Sheets, alerts and panels come one at a time, whatever happens meanwhile, and none is lost or answered twice.
@MainActor @Suite(.serialized) struct Questions {
    private func installer(_ title: String, suggesting program: ProgramView? = nil) -> Offer {
        var offer = Demo.offer(title, .install)
        offer.bottles = [Demo.notepad, Demo.sevenZip].map { BottleChoice(id: $0.bottle, name: $0.name) }
        offer.suggestedBottle = program?.bottle
        return offer
    }

    @Test func theNextFileDoesNotTakeOverAnswers() async throws {
        let fixture = await Fixture()
        let interface = Interface(fixture.model)
        fixture.model.sheet = .add(installer("Notepad++", suggesting: Demo.notepad))
        _ = try await interface.control("Install as:")
        fixture.model.sheet = nil
        fixture.model.sheet = .add(installer("Paint"))
        try await interface.waitFor("the second question") { interface.words.contains("Install “Paint”?") }
        try await interface.press("Install")
        await eventually { fixture.core.calls.last?.hasPrefix("install") == true }
        #expect(fixture.core.calls.last == "install /Users/you/Downloads/Paint.exe nil false")
    }

    /// Its sheet was closed and that of another program opened before the core answered.
    @Test func aLateAnswerDoesNotChangeAnotherSheet() async throws {
        let fixture = await Fixture()
        let other = AppModel.Sheet.fix(Demo.sevenZip, Demo.fixes[1])
        for refused in [false, true] {
            if refused { fixture.core.refuse("applyFix", "internal") }
            fixture.model.sheet = other
            await fixture.model.apply(Demo.fixes[0], to: try fixture.notepad)
            await fixture.model.undoFixes(of: try fixture.notepad)
            #expect(fixture.model.sheet == other)
        }
    }

    @Test func aFileOpenedTwiceIsAskedAboutOnce() async throws {
        let fixture = await Fixture()
        fixture.model.add(["/d/A Setup.exe"])
        fixture.model.add(["/d/A Setup.exe", "/d/B Setup.exe", "/d/B Setup.exe"])
        await eventually { fixture.model.sheet != nil }
        fixture.model.add(["/d/A Setup.exe"])
        #expect(fixture.model.waitingFiles.map(\.path) == ["/d/B Setup.exe"])
    }

    @Test func aSheetThatCameFirstKeepsItsPlace() async throws {
        let fixture = await Fixture()
        let offer = AppModel.Sheet.add(installer("Paint"))
        fixture.model.sheet = offer
        await fixture.model.beginFix(try fixture.notepad)
        #expect(fixture.model.sheet == offer)
        await fixture.model.open("/d/letter.txt", with: try fixture.notepad)
        #expect(fixture.model.sheet == offer)
        fixture.model.sheet = nil
        await eventually { fixture.model.sheet?.id == "fix" }
        fixture.model.sheet = nil
        await eventually { fixture.model.sheet?.id == "access" }
    }

    @Test func aJobAsksAfterTheSheetBefore() async throws {
        let fixture = await Fixture()
        fixture.model.sheet = .add(installer("Paint"))
        let id = try await fixture.core.demo.install(path: "/d/choose me.exe", bottle: nil, showInstaller: false)
        await eventually { fixture.model.job(id)?.needsAnswer == true }
        fixture.model.sheet = nil
        await eventually { fixture.model.sheet?.id == "choose" }
    }

    @Test func aFailureOfTheClosedSettingsWindowHoldsUpNothing() async throws {
        let fixture = await Fixture()
        let interface = Interface(fixture.model)
        fixture.core.refuse("exportEngine", "disk-full")
        await fixture.model.saveEngineCopy()
        fixture.model.add(["/d/A Setup.exe"])
        try await interface.press("OK")
        await eventually { fixture.model.sheet?.id == "add" }
    }

    @Test func theSettingsWindowShowsItsFailuresWhileItIsOpen() async throws {
        let fixture = await Fixture()
        let interface = Interface(fixture.model)
        let settings = OffscreenWindow(
            NSHostingView(rootView: SettingsPane().environment(fixture.model)), size: CGSize(width: 540, height: 500), styleMask: [.titled, .closable])
        try await interface.waitFor("Settings") {
            settings.layoutIfNeeded()
            return fixture.model.isSettingsOpen
        }
        fixture.core.refuse("exportEngine", "disk-full")
        await fixture.model.saveEngineCopy()
        try await interface.waitFor("its alert") {
            settings.layoutIfNeeded()
            return settings.ourSheet != nil
        }
        #expect(!interface.isShowingSheet)
        settings.contentView = nil
        await eventually("its end is noticed") { !fixture.model.isSettingsOpen }
    }

    @Test func savingAtTheSecondAttemptClosesAdvanced() async throws {
        let fixture = await Fixture()
        let interface = Interface(fixture.model)
        var edited = Demo.notepad
        edited.settings.graphics = "compatible"
        fixture.core.refuse("saveSettings", "bad-data", actions: [.retry])
        fixture.model.sheet = .advanced(edited)
        try await interface.press("Done")
        await eventually { fixture.model.failure != nil }
        await fixture.model.answer(try #require(fixture.model.failure), with: .retry)
        #expect(try fixture.notepad.settings == edited.settings)
        #expect(fixture.model.sheet == nil)
    }

    @Test func aPanelIsOpenOnce() async throws {
        let fixture = await Fixture()
        async let first: Void = fixture.model.chooseProgramsToAdd(.folder)
        async let second: Void = fixture.model.chooseProgramsToAdd(.folder)
        _ = await (first, second)
        #expect(fixture.desktop.panels == 1)
    }

    @Test func aRestartWithNothingElseOpenNamesNobody() async throws {
        for state in [RunState.running, .idle] {
            var changed = Demo.notepad
            changed.state = state
            changed.restartNeeded = true
            let model = await Fixture(Demo.library([changed])).model
            model.askToRestart(changed)
            #expect(model.failure?.message.body.hasSuffix("opens. Unsaved work in it will be lost if you restart it now.") == true)
        }
    }

    @Test func everythingARestartClosesIsNamed() async throws {
        let programs = ["Writer", "Calc"].map { Demo.program($0, $0, bottle: "office", state: .running) }
        let fixture = await Fixture(Demo.library(programs))
        let interface = Interface(fixture.model)
        fixture.model.sheet = .access(programs[0], file: "/d/letter.txt")
        try await interface.waitFor("the warning") { interface.words.contains("“Writer” and “Calc” are open and will be closed first") }
        fixture.model.sheet = nil
        await fixture.model.addFolder(to: programs[0])
        try await interface.waitFor("the warning") {
            interface.words.contains("Restart Now") && interface.words.contains("“Writer” and “Calc” are open and will be closed first")
        }
    }
}
