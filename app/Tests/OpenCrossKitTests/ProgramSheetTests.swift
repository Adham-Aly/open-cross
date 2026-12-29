import AppKit
import CoreBindings
import SwiftUI
import Testing

@testable import OpenCrossKit

@Suite struct AdvancedDrafts {
    private typealias Variable = AdvancedDraft.Variable

    private static func settings(_ change: (inout SettingsView) -> Void = { _ in }) -> SettingsView {
        var settings = SettingsView.defaults
        change(&settings)
        return settings
    }

    @Test func nothingChangedMeansTheSameSettings() {
        let settings = Self.settings {
            $0.graphics = "compatible"
            $0.arguments = "-windowed \"C:\\My Games\\a b.ini\""
            $0.environment = ["A=1", "EMPTY=", "PAIR=a=b", "SPACES= x "]
            $0.language = "ja_JP"
        }
        let draft = AdvancedDraft(settings)
        #expect(draft.result == settings)
        #expect(draft.variables.map(\.name) == ["A", "EMPTY", "PAIR", "SPACES"])
        #expect(draft.variables.map(\.value) == ["1", "", "a=b", " x "])
        #expect(draft.canBeSaved)
    }

    @Test func restoringDefaults() {
        var draft = AdvancedDraft(
            Self.settings {
                $0 = SettingsView(
                    graphics: "alternative", maths: "fast", hideDirect3d12: true, appleOpengl: true, oldProgramMode: true,
                    performanceOverlay: true, arguments: "--launcher", environment: ["A=1"], highResolution: false, fastSync: false,
                    language: "de_DE")
            })
        #expect(!draft.isDefault)
        draft.restoreDefaults()
        #expect(draft.isDefault)
        let expected = Self.settings {
            $0.arguments = "--launcher"
            $0.highResolution = false
        }
        #expect(draft.result == expected, "the arguments of the installer's shortcut and the switch in the details stay")
    }

    @Test func rowsThatWereNotUsedDoNotCount() {
        var draft = AdvancedDraft(.defaults)
        draft.variables.append(Variable())
        #expect(draft.isDefault)
        #expect(draft.canBeSaved)
        #expect(draft.result == .defaults)
    }

    @Test func blanksAroundNamesAndArgumentsGo() {
        var draft = AdvancedDraft(.defaults)
        draft.settings.arguments = "  -a b  "
        draft.variables = [Variable(name: " LOG ", value: " 1")]
        #expect(draft.result.arguments == "-a b")
        #expect(draft.result.environment == ["LOG= 1"])
    }

    @Test func whatCannotBeSaved() {
        var draft = AdvancedDraft(.defaults)
        draft.variables = [
            Variable(name: "Log", value: "1"), Variable(name: "LOG", value: "2"), Variable(name: "", value: "3"),
            Variable(name: "A=B", value: ""), Variable(name: "LINES", value: "a\nb"),
        ]
        #expect(
            draft.variables.map(draft.refusal) == [
                nil, Strings.Program.variableTwice("LOG"), Strings.Program.variableNeedsName, Strings.Program.variableHasEquals,
                Strings.Program.variableOneLine,
            ])
        #expect(!draft.canBeSaved)
        draft.variables.removeLast(4)
        #expect(draft.canBeSaved)
        draft.settings.arguments = "-a\n-b"
        #expect(draft.argumentsRefusal != nil)
        #expect(!draft.canBeSaved)
    }

    @Test func languages() {
        let english = Locale(identifier: "en_US")
        let all = LanguageChoice.all(with: "", locale: english)
        #expect(all.map(\.id).contains("ja_JP"))
        #expect(all.map(\.name) == all.map(\.name).sorted { $0.localizedStandardCompare($1) == .orderedAscending })
        #expect(Set(all.map(\.name)).count == all.count)
        #expect(LanguageChoice.all(with: "de_DE", locale: english) == all)
        #expect(LanguageChoice.all(with: "de_AT", locale: english).contains { $0.id == "de_AT" }, "what is set is always shown")
    }
}

@Suite struct ProgramNames {
    @Test(arguments: ["a", " Notes ", "Notepad++", String(repeating: "ä", count: 100), "名前", "A/B: C"])
    func allowed(name: String) { #expect(ProgramName.refusal(of: name) == nil) }

    @Test func refused() {
        #expect(ProgramName.refusal(of: "") == Strings.Program.nameMissing)
        #expect(ProgramName.refusal(of: " \n ") == Strings.Program.nameMissing)
        #expect(ProgramName.refusal(of: String(repeating: "a", count: 101)) == Strings.Program.nameTooLong(100))
        #expect(ProgramName.refusal(of: "a\nb") == Strings.Program.nameHasControlCharacters)
    }
}

/// What Return and Escape do, in a window that is never on the screen.
@MainActor @Suite struct ProgramSheetKeys {
    private enum Key: UInt16 {
        case `return` = 36
        case escape = 53
        var text: String { self == .return ? "\r" : "\u{1b}" }
    }

    private func press(_ key: Key, in sheet: AppModel.Sheet, of model: AppModel) async throws {
        model.sheet = sheet
        let view = NSHostingView(rootView: SheetContent(sheet: sheet).environment(model))
        let window = OffscreenWindow(view, size: view.fittingSize, styleMask: .borderless)
        let event = try #require(
            NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil,
                characters: key.text, charactersIgnoringModifiers: key.text, isARepeat: false, keyCode: key.rawValue))
        // The buttons take their shortcuts some turns of the run loop after the view was made.
        await eventually("no button of \(sheet.id) answers \(key)") {
            window.layoutIfNeeded()
            return window.performKeyEquivalent(with: event)
        }
        // Buttons act a moment after the key.
        await eventually("\(key) does nothing in \(sheet.id)") { model.sheet != sheet || model.failure != nil }
        window.contentView = nil
    }

    private static let sheets: [AppModel.Sheet] = [
        .delete(Demo.steam), .undo(Demo.notepad), .rename(Demo.notepad), .advanced(Demo.notepad), .fix(Demo.notepad, Demo.fixes[0]),
        .fix(Demo.notepad, nil),
    ]

    @Test func escapeClosesAndChangesNothing() async throws {
        for sheet in Self.sheets {
            let fixture = await Fixture()
            try await press(.escape, in: sheet, of: fixture.model)
            #expect(fixture.model.sheet == nil, "\(sheet.id)")
            #expect(fixture.core.calls == ["startup"], "\(sheet.id)")
        }
    }

    @Test func returnDestroysNothing() async throws {
        for sheet in [AppModel.Sheet.delete(Demo.steam), .undo(Demo.notepad)] {
            let fixture = await Fixture()
            try await press(.return, in: sheet, of: fixture.model)
            #expect(fixture.model.sheet == nil, "\(sheet.id)")
            #expect(fixture.core.calls == ["startup"], "\(sheet.id)")
        }
    }

    @Test func returnAppliesAFix() async throws {
        let fixture = await Fixture()
        try await press(.return, in: .fix(Demo.notepad, Demo.fixes[0]), of: fixture.model)
        await eventually { fixture.model.fixStage == .applied }
        #expect(fixture.core.calls.last == "applyFix notepad use-direct3d11")
    }

    /// The engine for macOS 26 lacks the last choice. One that was made with another engine stays.
    @Test func onlyTheGraphicsOfItsEngineCanBeChosen() async throws {
        var program = Demo.notepad
        #expect(Strings.Program.graphicsChoices(for: program).map(\.0) == ["automatic", "compatible", "alternative"])
        (program.hasAlternativeGraphics, program.settings.graphics) = (false, "alternative")
        #expect(Strings.Program.graphicsChoices(for: program).map(\.0) == ["automatic", "compatible"])
        let fixture = await Fixture(Demo.library([program]))
        let interface = Interface(fixture.model)
        fixture.model.sheet = .advanced(program)
        try await interface.press(Strings.Common.done)
        await eventually { fixture.model.sheet == nil }
        #expect(!fixture.core.calls.contains { $0.hasPrefix("saveSettings") })
    }

    @Test func aCommandGoesBackToAdvancedWithItsDraft() async throws {
        let fixture = await Fixture()
        var edited = Demo.notepad
        edited.settings.graphics = "compatible"
        try await press(.escape, in: .command(edited), of: fixture.model)
        #expect(fixture.model.sheet == .advanced(edited))
        #expect(fixture.core.calls == ["startup"], "nothing is saved before Done")
    }

    @Test func doneSavesTheDraftAndCloses() async throws {
        let fixture = await Fixture()
        var edited = Demo.notepad
        edited.settings.graphics = "compatible"
        try await press(.return, in: .advanced(edited), of: fixture.model)
        await eventually { fixture.model.sheet == nil && fixture.model.program("notepad")?.settings == edited.settings }
    }

    @Test func whatTheCoreRefusesStaysOpen() async throws {
        let fixture = await Fixture()
        var edited = Demo.notepad
        edited.settings.environment = ["PATH=x"]
        fixture.core.refuse("saveSettings", "setting-refused")
        try await press(.return, in: .advanced(edited), of: fixture.model)
        await eventually { fixture.model.failure?.message.code == "setting-refused" }
        #expect(fixture.model.sheet == .advanced(edited))
        #expect(try fixture.notepad.settings == Demo.notepad.settings)
    }
}

/// The sheets over the main window, used through what their controls offer to VoiceOver.
@MainActor @Suite(.serialized) struct ProgramSheetsInUse {
    @Test func aFixIsAppliedAndTried() async throws {
        let fixture = await Fixture()
        let interface = Interface(fixture.model)
        await fixture.model.beginFix(try fixture.notepad)
        try await interface.press(Strings.Program.apply)
        try await interface.press(Strings.Common.open)
        await eventually { fixture.model.sheet == nil && fixture.core.calls.last == "openProgram notepad" }
        #expect(fixture.core.calls.contains("applyFix notepad use-direct3d11"))
    }

    @Test func aFixForAnOpenProgramRestartsIt() async throws {
        var open = Demo.notepad
        open.state = .running
        let fixture = await Fixture(Demo.library([open]))
        let interface = Interface(fixture.model)
        await fixture.model.beginFix(open)
        try await interface.press(Strings.Program.apply)
        try await interface.press(Strings.Common.restartNow)
        await eventually { fixture.core.calls.suffix(2) == ["stop notepad", "openProgram notepad"] }
    }

    @Test func theQuestionToRestartIsAnsweredAfterAFixWasUndone() async throws {
        var open = Demo.notepad
        open.state = .running
        open.restartNeeded = true
        open.fixes = [Demo.fixes[0].title]
        let fixture = await Fixture(Demo.library([open]))
        let interface = Interface(fixture.model)
        fixture.model.showDetails(of: open.id)
        await fixture.model.beginFix(open)
        try await interface.press(Strings.Program.undoAll)
        try await interface.waitFor("the end of the fixes") { interface.words.contains(Strings.Program.undone) }
        try await interface.press(Strings.Common.cancel)
        try await interface.waitFor("the window") { !interface.isShowingSheet }
        try await interface.press(Strings.Common.restartNow)
        try await interface.press(Strings.Model.later)
        await eventually { !interface.isShowingSheet && fixture.model.failure == nil }
        #expect(!fixture.core.calls.contains("stop notepad"))
        try await interface.press(Strings.Common.restartNow)
        try await interface.waitFor("the question") { interface.isShowingSheet }
        try await interface.press(Strings.Common.restartNow)
        await eventually { !interface.isShowingSheet && fixture.core.calls.suffix(2) == ["stop notepad", "openProgram notepad"] }
    }

    @Test func undoingAllFixesStartsOver() async throws {
        var tried = Demo.notepad
        tried.fixes = Demo.fixes.map(\.title)
        let fixture = await Fixture(Demo.library([tried]))
        let interface = Interface(fixture.model)
        await fixture.model.beginFix(tried)
        try await interface.press(Strings.title(of: .copyReport))
        try await interface.waitFor("the report") { interface.words.contains(Strings.Report.title("Notepad++")) }
        #expect(!fixture.desktop.actions.contains(.copy(Demo.report("Notepad++"))), "it is read before it is copied")
        try await interface.press(Strings.Report.copy)
        #expect(fixture.desktop.actions.contains(.copy(Demo.report("Notepad++"))))
        try await interface.press(Strings.Program.undoAll)
        try await interface.waitFor("the first fix") { interface.words.contains(Strings.Program.title(of: Demo.fixes[0].title)) }
        try await interface.waitFor("the word that they are undone") { interface.words.contains(Strings.Program.undone) }
        #expect(fixture.model.program("notepad")?.fixes.isEmpty == true)
    }

    @Test func advancedKeepsItsDraftBehindOtherSheets() async throws {
        var changed = Demo.notepad
        changed.settings.performanceOverlay = true
        let fixture = await Fixture(Demo.library([changed]))
        let interface = Interface(fixture.model)
        fixture.model.sheet = .advanced(changed)
        try await interface.press(Strings.Program.restoreDefaults)
        try await interface.press(Strings.Program.runCommand)
        try await interface.waitFor("the command sheet") { interface.words.contains(Strings.Program.outputLater) }
        try await interface.press(Strings.Common.close)
        try await interface.press(Strings.title(of: .copyReport))
        try await interface.waitFor("the report") { interface.words.contains(Strings.Report.title("Notepad++")) }
        try await interface.press(Strings.Common.cancel)
        try await interface.press(Strings.Common.done)
        await eventually { fixture.model.sheet == nil && fixture.model.program("notepad")?.settings.performanceOverlay == false }
        #expect(fixture.core.calls == ["startup", "report notepad", "saveSettings notepad"])
    }

    @Test func defaultsAreRestoredWithDone() async throws {
        var changed = Demo.notepad
        changed.settings.graphics = "compatible"
        changed.settings.environment = ["A=1"]
        let fixture = await Fixture(Demo.library([changed]))
        let interface = Interface(fixture.model)
        fixture.model.sheet = .advanced(changed)
        try await interface.press(Strings.Program.restoreDefaults)
        try await interface.waitFor("the row to go") { !interface.words.contains(Strings.Program.removeVariable("A")) }
        #expect(fixture.model.program("notepad")?.settings == changed.settings)
        try await interface.press(Strings.Common.done)
        await eventually { fixture.model.program("notepad")?.settings == .defaults }
    }

    @Test func windowsIsNotRestartedUnderAnOpenProgram() async throws {
        var open = Demo.notepad
        open.state = .running
        let fixture = await Fixture(Demo.library([open]))
        let interface = Interface(fixture.model)
        fixture.model.sheet = .advanced(open)
        try await interface.press(Strings.Program.title(of: .restart))
        try await interface.press(Strings.Program.title(of: .registry))
        await eventually { fixture.core.calls.last == "runTool notepad registry" }
        #expect(!fixture.core.calls.contains("runTool notepad restart"))
    }

    @Test func whatDoesSomethingStandsRight() async throws {
        var open = Demo.notepad
        open.state = .running
        var blocked = Demo.offer("Paint", .install)
        blocked.blocked = true
        let sheets: [(AppModel.Sheet, String, String)] = [
            (.delete(open), Strings.Common.cancel, Strings.Delete.button(open, Demo.removeOffer(for: open, in: [open]))), (.undo(open), Strings.Common.cancel, Strings.Program.undo),
            (.fix(open, Demo.fixes[0], .applied), Strings.Common.done, Strings.Common.restartNow),
            (.add(blocked), Strings.Common.cancel, Strings.Add.tryAnyway),
        ]
        for (sheet, harmless, other) in sheets {
            let fixture = await Fixture(Demo.library([open]))
            let interface = Interface(fixture.model)
            fixture.model.sheet = sheet
            let left = try await interface.frame(of: harmless), right = try await interface.frame(of: other)
            #expect(left.maxX < right.minX, "\(other)")
        }
    }

    @Test func aGameIsPlayedAfterAFix() async throws {
        let fixture = await Fixture()
        let interface = Interface(fixture.model)
        fixture.model.sheet = .fix(Demo.steamGame, Demo.fixes[0], .applied)
        try await interface.press(Strings.Home.play)
        await eventually { fixture.model.sheet == nil && fixture.core.calls.last == "openProgram \(Demo.steamGame.id)" }
    }

    @Test func aClickOnTheNameInTheDetailsRenames() async throws {
        let fixture = await Fixture()
        let interface = Interface(fixture.model)
        fixture.model.showDetails(of: "notepad")
        try await interface.press(Demo.notepad.name, hint: Strings.LibraryPage.renameHint)
        await eventually { fixture.model.sheet == .rename(Demo.notepad) }
    }
}

@MainActor @Suite struct WhatIsClosedFirst {
    @Test func anyProgramOfTheSameWindows() async throws {
        var game = Demo.steamGame
        game.state = .running
        let fixture = await Fixture(Demo.library([Demo.notepad, Demo.steam, game]))
        #expect(fixture.model.openPrograms(with: Demo.steam).map(\.id) == [game.id])
        #expect(fixture.model.openPrograms(with: Demo.notepad).isEmpty)
        #expect(Strings.Program.closedFirst(["A"]).hasPrefix("“A” is open"))
        #expect(Strings.Program.closedFirst(["A", "B"]).contains("Unsaved work in them"))
    }
}
