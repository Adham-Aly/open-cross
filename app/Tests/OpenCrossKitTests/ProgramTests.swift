import CoreBindings
import Testing

@testable import OpenCrossKit

@MainActor @Suite struct Programs {
    @Test func theCardsAreSortedAndSearched() async {
        let fixture = await Fixture()
        #expect(fixture.model.cards.map(\.target) == ["notepad", "steam", "7zip", "putty", "audacity", "office", "tool"])
        #expect(fixture.model.cards[1].others.map(\.id) == ["game"])
        fixture.model.search = "note"
        #expect(!fixture.model.showsSearch)
        #expect(fixture.model.cards.count == 7, "a search field that is not shown must not hide anything")

        let more = await Fixture(Demo.library(Demo.programs + [Demo.program("nine", "Nine")]))
        more.model.search = " NOTE "
        #expect(more.model.showsSearch)
        #expect(more.model.cards.map(\.target) == ["notepad"])
        #expect(more.model.selection == "notepad", "Return opens it")
        more.model.search = "lighthouse"
        #expect(more.model.selection == "game")
        #expect(more.model.cards.map(\.target) == ["game"])
    }

    @Test func aProgramThatIsBeingOpenedSaysSoAtOnce() async throws {
        let fixture = await Fixture()
        fixture.core.hold("openProgram")
        async let opened: Void = fixture.model.open(try fixture.notepad)
        await eventually { fixture.model.opening == ["notepad"] }
        #expect(fixture.model.asShown(try fixture.notepad).state == .starting)
        // A second press, as with a double click on the button.
        await fixture.model.open(try fixture.notepad)
        fixture.core.release("openProgram")
        try await opened
        #expect(fixture.core.calls.filter { $0.hasPrefix("openProgram") }.count == 1)
        #expect(fixture.model.opening.isEmpty)
    }

    @Test func pressingACardDoesWhatItsButtonDoes() async throws {
        let failed = Demo.job("j", "Paint", .failed, message: Demo.installerFailed("Paint"))
        let fixture = await Fixture(Demo.library(jobs: [failed]))
        let model = fixture.model
        #expect(model.selection == "j", "the first card, so that Return does something")
        await model.press("j")
        #expect(model.showsDetails)
        await model.press("7zip")
        #expect(model.selection == "7zip")
        #expect(fixture.core.calls.last == "openProgram 7zip")
        await model.press(HomeTarget.add)
        await eventually { fixture.core.calls.last?.hasPrefix("inspect") == true }
    }

    @Test func typingFindsAProgram() async {
        let model = await Fixture().model
        model.select(startingWith: "PU")
        #expect(model.selection == "putty")
        model.select(startingWith: "the l")
        #expect(model.selection == "game", "also in the card of another")
        model.select(startingWith: "zzz")
        #expect(model.selection == "game")
    }

    @Test func showingFewerKeepsTheSelectionInSight() async throws {
        let model = await Fixture(Demo.library(Demo.steam(games: 12))).model
        let steam = try #require(model.cards.first)
        for (selected, then) in [("steam-9", "steam"), (HomeTarget.fewer(of: steam.id), "steam"), (HomeTarget.add, HomeTarget.add)] {
            model.expanded = [steam.id]
            model.selection = selected
            model.fold(steam)
            #expect(model.expanded.isEmpty)
            #expect(model.selection == then)
        }
    }

    @Test func behindOtherWindowsTheCardsGetIntoOrder() async throws {
        let fixture = await Fixture()
        fixture.model.isInFront = true
        await fixture.model.open(try #require(fixture.model.program("putty")))
        await eventually { fixture.model.program("putty")?.state == .running }
        #expect(fixture.model.cards.first?.target == "notepad")
        fixture.model.isInFront = false
        #expect(fixture.model.cards.first?.target == "putty")
    }

    @Test func theLastUsedComeFirstAlthoughTheWindowIsThereBeforeThem() async {
        let model = AppModel(core: DemoCore(Demo.library([Demo.archive, Demo.editor, Demo.audio])), desktop: DemoDesktop())
        model.isInFront = true
        await model.start()
        #expect(model.cards.map(\.target) == ["editor", "audio", "archive"])
        #expect(model.selection == "editor")
    }

    @Test func openStopAndEverythingBetween() async throws {
        let fixture = await Fixture()
        await fixture.model.run(.open, on: try fixture.notepad)
        await eventually { fixture.model.program("notepad")?.state == .running }
        let running = try fixture.notepad
        #expect(!fixture.model.canRun(.open, on: running))
        #expect(fixture.model.canRun(.stop, on: running))
        await fixture.model.run(.stop, on: running)
        #expect(try fixture.notepad.state == .idle)
    }

    @Test func whatEachProgramOffers() async throws {
        let fixture = await Fixture()
        let game = Demo.steamGame
        #expect(fixture.model.canRun(.openFile, on: Demo.notepad))
        #expect(!fixture.model.canRun(.openFile, on: game))
        #expect(!fixture.model.canRun(.hide, on: Demo.notepad))
        #expect(fixture.model.canRun(.hide, on: game))
        #expect(!fixture.model.canRun(.undoInstall, on: Demo.notepad))
        await fixture.model.run(.hide, on: game)
        #expect(!fixture.model.shownLibrary.programs.contains { $0.id == game.id })
        #expect(fixture.model.hiddenPrograms(besides: Demo.steam).map(\.id) == [game.id])
        #expect(!fixture.model.canRun(.hide, on: Demo.steam), "the last shown program must stay")
    }

    @Test func sheetsOfTheMenu() async throws {
        let fixture = await Fixture()
        let notepad = try fixture.notepad
        for (command, sheet) in [
            (ProgramCommand.rename, AppModel.Sheet.rename(notepad)), (.undoInstall, .undo(notepad)), (.advanced, .advanced(notepad)),
            (.delete, .delete(notepad)), (.tryFix, .fix(notepad, Demo.fixes[0])),
        ] {
            fixture.model.sheet = nil
            await fixture.model.run(command, on: notepad)
            #expect(fixture.model.sheet == sheet)
        }
        await fixture.model.run(.delete, on: Demo.steamGame)
        #expect(fixture.core.calls.last == "remove game", "Steam asks itself before it deletes a game")
    }

    @Test func changes() async throws {
        let fixture = await Fixture()
        let notepad = try fixture.notepad
        await fixture.model.rename(notepad, to: "  ")
        await fixture.model.rename(notepad, to: "Notepad++")
        await fixture.model.save(notepad.settings, for: notepad)
        #expect(fixture.core.calls == ["startup"], "nothing changed, nothing to do")
        await fixture.model.rename(notepad, to: " Notes ")
        #expect(try fixture.notepad.name == "Notes")
        await fixture.model.setHighResolution(true, for: notepad)
        #expect(try fixture.notepad.settings.highResolution)
        await fixture.model.duplicate(try fixture.notepad)
        #expect(fixture.model.library.programs.count == 9)
        await fixture.model.undoInstall(of: notepad)
        await fixture.model.delete(notepad)
        #expect(fixture.core.calls.suffix(2) == ["undoInstall notepad", "remove notepad"])
        #expect(fixture.model.program("notepad") == nil)
    }

    @Test func aDeletedProgramIsNoLongerSelected() async throws {
        let fixture = await Fixture()
        fixture.model.selection = "notepad"
        await fixture.model.delete(try fixture.notepad)
        #expect(fixture.model.selection == nil)
    }

    @Test func aFileTheProgramCannotSee() async throws {
        let fixture = await Fixture()
        let notepad = try fixture.notepad
        await fixture.model.run(.openFile, on: notepad)
        let file = "/Users/you/Documents/letter.txt"
        #expect(fixture.model.sheet == .access(notepad, file: file))
        #expect(fixture.model.failure == nil)
        await fixture.model.openCopy(of: file, with: notepad)
        #expect(fixture.core.calls.last == "openFile notepad \(file) true")
        #expect(fixture.model.sheet == nil)

        await eventually { fixture.model.program("notepad")?.state == .running }
        await fixture.model.addFolder(of: file, writable: true, to: notepad)
        #expect(
            fixture.core.calls.suffix(3) == [
                "addFolder notepad /Users/you/Documents true", "stop notepad", "openFile notepad \(file) false",
            ])
        #expect(fixture.model.failure == nil)
    }

    @Test func aFolderAddedToARunningProgramNeedsARestart() async throws {
        let fixture = await Fixture()
        await fixture.model.addFolder(to: try fixture.notepad)
        #expect(fixture.model.failure == nil)
        await fixture.model.open(try fixture.notepad)
        await eventually { fixture.model.program("notepad")?.state == .running }
        let folder = try #require(try fixture.notepad.folders.first)
        await fixture.model.remove(folder, from: try fixture.notepad)
        let question = try #require(fixture.model.failure)
        #expect(fixture.model.buttons(for: question).map(\.title) == ["Restart Now", "Later"])
        await fixture.model.answer(question, with: .stopAndContinue)
        #expect(fixture.core.calls.suffix(3) == ["removeFolder notepad M:", "stop notepad", "openProgram notepad"])
        #expect(fixture.model.failure == nil)
    }

    @Test func aProgramThatEndsBadlyIsShown() async throws {
        let problem = Demo.noWindow("7-Zip")
        let programs = Demo.programs.map { program in
            var program = program
            if program.id == "7zip" { program.problem = problem }
            return program
        }
        let fixture = await Fixture(Demo.library(programs))
        fixture.core.send(.problem(program: "7zip", message: problem))
        await eventually { fixture.model.selection == "7zip" }
        #expect(fixture.model.showsDetails)
        #expect(fixture.desktop.actions == [.activate, .announce(problem.title)])
        let buttons = fixture.model.buttons(for: problem, about: .program("7zip"))
        #expect(buttons.map(\.action) == [.tryFix, .copyReport, .showLog])
        await fixture.model.run(.showLog, of: problem, about: .program("7zip"))
        #expect(fixture.desktop.actions.last == .openLog("/Users/you/Library/Logs/OpenCross/7zip.log"))
        await fixture.model.run(.copyReport, of: problem, about: .program("7zip"))
        guard case .report(let report)? = fixture.model.sheet else { return #expect(Bool(false), "nothing is copied unseen") }
        #expect(report == .init(name: "7-Zip", text: Demo.report("7-Zip")))
        fixture.model.copy(report)
        #expect(fixture.desktop.actions.suffix(2) == [.copy(report.text), .announce(Strings.Report.copied)])
        #expect(fixture.model.sheet == nil && fixture.model.note?.text == Strings.Report.copied)
        await fixture.model.run(.tryFix, of: problem, about: .program("7zip"))
        #expect(fixture.core.calls.last == "nextFix 7zip")
        await fixture.model.run(.dismiss, of: problem, about: .program("7zip"))
        #expect(fixture.model.program("7zip")?.problem == nil)
    }

    @Test func fixesOneAfterAnother() async throws {
        let fixture = await Fixture()
        let model = fixture.model
        for (index, fix) in Demo.fixes.enumerated() {
            await model.beginFix(try fixture.notepad)
            #expect(model.sheet == .fix(try fixture.notepad, fix))
            #expect(model.fixStage == .offered)
            await model.apply(fix, to: try fixture.notepad)
            #expect(model.fixStage == .applied)
            #expect(try fixture.notepad.fixes == Demo.fixes.prefix(index + 1).map(\.title))
            model.sheet = nil
        }
        await model.beginFix(try fixture.notepad)
        #expect(model.sheet == .fix(try fixture.notepad, nil))
        await model.undoFixes(of: try fixture.notepad)
        #expect(try fixture.notepad.fixes.isEmpty)
        #expect(model.sheet == .fix(try fixture.notepad, Demo.fixes[0]))
    }

    /// Without a fix the last sheet still leads to what else can be done.
    @Test func withoutAFixTheOtherWaysAreOffered() async throws {
        let program = Demo.withOtherWays
        let fixture = await Fixture(Demo.library([program]))
        fixture.model.selection = program.id
        #expect(!fixture.model.canRun(.tryFix, on: program), "it would lead nowhere")
        let interface = Interface(fixture.model)
        fixture.model.sheet = .fix(program, nil)
        try await interface.waitFor("the ways") { interface.words.contains(Strings.Program.noFixLeft) }
        #expect(!interface.words.contains(Strings.Program.noneLeft))
        try await interface.control(Strings.Model.addFile)
        try await interface.press(Strings.title(of: .chooseProgram))
        await eventually { fixture.core.calls.contains("startChoices \(program.id)") || fixture.model.sheet != .fix(program, nil) }
        guard case .fix? = fixture.model.sheet else { return }
        Issue.record("the sheet is still open")
    }

    @Test func aFixThatFailsIsOfferedAgain() async throws {
        let fixture = await Fixture()
        await fixture.model.beginFix(try fixture.notepad)
        fixture.core.refuse("applyFix", "bottle-busy", actions: [.stopAndContinue, .dismiss])
        await fixture.model.apply(Demo.fixes[0], to: try fixture.notepad)
        #expect(fixture.model.fixStage == .offered)
        let failure = try #require(fixture.model.failure)
        await fixture.model.answer(failure, with: .stopAndContinue)
        #expect(fixture.core.calls.suffix(2) == ["stop notepad", "applyFix notepad use-direct3d11"])
        #expect(fixture.model.fixStage == .applied)
    }

    @Test func aFixWithADownloadFollowsItsJob() async {
        let fixture = await Fixture()
        fixture.model.sheet = .fix(Demo.notepad, Demo.fixes[0], .applying(job: "c"))
        var job = Demo.job("c", "Visual C++", .downloading, kind: .component)
        await fixture.core.demo.publish(job)
        await eventually { fixture.model.job("c") != nil }
        #expect(fixture.model.fixStage == .applying(job: "c"))
        job.phase = .done
        await fixture.core.demo.publish(job)
        await eventually { fixture.model.fixStage == .applied }

        fixture.model.sheet = .fix(Demo.notepad, Demo.fixes[0], .applying(job: "d"))
        await fixture.core.demo.publish(Demo.job("d", "Visual C++", .failed, kind: .component))
        await eventually { fixture.model.sheet == nil }
        #expect(fixture.model.selection == "d")
    }

    @Test func quickChangesAreMadeInOrder() async throws {
        let fixture = await Fixture()
        let notepad = try fixture.notepad
        // The second press comes before the first is saved.
        let presses = [true, false, true, false].map { on in Task { await fixture.model.setHighResolution(on, for: notepad) } }
        for press in presses { await press.value }
        #expect(fixture.core.calls.filter { $0.hasPrefix("saveSettings") }.count == 4)
        await fixture.model.rename(notepad, to: "Notes")
        #expect(try fixture.notepad.settings.highResolution == false)
        #expect(try fixture.notepad.name == "Notes")
    }

    @Test func aHiddenProgramIsNoLongerSelected() async throws {
        let fixture = await Fixture()
        fixture.model.selection = Demo.steamGame.id
        await fixture.model.run(.hide, on: Demo.steamGame)
        #expect(fixture.model.selection == nil)
    }

    @Test func aFailedCallCanBeMadeAgain() async throws {
        let fixture = await Fixture()
        fixture.core.refuse("openProgram", "did-not-stop", actions: [.retry, .dismiss])
        await fixture.model.open(try fixture.notepad)
        let failure = try #require(fixture.model.failure)
        #expect(fixture.model.buttons(for: failure).map(\.action) == [.retry, .dismiss])
        await fixture.model.answer(failure, with: .retry)
        #expect(fixture.model.failure == nil)
        #expect(fixture.core.calls.suffix(2) == ["openProgram notepad", "openProgram notepad"])
        fixture.core.refuse("stop", "cancelled")
        await fixture.model.stop(try fixture.notepad)
        #expect(fixture.model.failure == nil, "what the user stopped is not an error")
    }

    @Test func toolsAndPlaces() async throws {
        let fixture = await Fixture()
        let notepad = try fixture.notepad
        await fixture.model.run(.registry, in: notepad)
        #expect(fixture.core.calls.last == "runTool notepad registry")
        #expect(await fixture.model.run(command: "cmd /c dir", in: notepad)?.contains("Program Files") == true)
        fixture.core.refuse("runCommand", "internal")
        #expect(await fixture.model.run(command: "x", in: notepad) == nil)
        #expect(fixture.model.failure?.message.code == "internal")
        fixture.model.failure = nil

        fixture.model.showFiles(of: notepad)
        fixture.model.showLauncher(of: notepad)
        await fixture.model.showCDrive(of: notepad)
        #expect(
            fixture.desktop.actions == [
                .reveal("/Users/you/OpenCross/Files/Notepad++"),
                .reveal("/Users/you/Applications/OpenCross Apps/Notepad++.app"),
                .reveal("/Users/you/Library/Application Support/OpenCross/notepad/drive_c"),
            ])
    }

    /// It is closed first, and between the two calls an update could have closed the app.
    @Test func anUpdateWaitsUntilTheSavesAreBack() async throws {
        var open = Demo.notepad
        open.state = .running
        let fixture = await Fixture(Demo.library([open]))
        var asked: [String] = []
        let update = Task {
            try await fixture.model.untilNothingIsInUse()
            asked = fixture.core.calls
        }
        // Let it wait before anything ends.
        for _ in 0..<20 { await Task.yield() }
        await fixture.model.bringBack(Demo.savesCopy(open.name, path: "/d/saves", programs: [open.id]), to: open)
        try await update.value
        #expect(asked.suffix(2).map { $0.split(separator: " ")[0] } == ["stop", "bringSavesBack"])
        #expect(!fixture.model.isInUse)
    }

    @Test func settingsWindow() async {
        let fixture = await Fixture()
        await fixture.model.loadStorage()
        #expect(fixture.model.storage == Demo.storage)
        fixture.desktop.folder = "/Volumes/Games"
        await fixture.model.changeSteamFolder()
        await fixture.model.deleteDownloads()
        #expect(fixture.model.storage?.steamDir == "/Volumes/Games")
        #expect(fixture.model.storage?.downloadsBytes == 0)
        fixture.core.refuse("exportEngine", "disk-full", actions: [.retry])
        await fixture.model.saveEngineCopy()
        #expect(fixture.core.calls.last == "exportEngine /Volumes/Games")
        #expect(fixture.model.failure?.subject == .settings)
    }
}
