import CoreBindings
import Foundation
import Testing

@testable import OpenCrossKit

/// The model on the real core and the fake engine. No program here has a window.
@MainActor @Suite(.serialized, .timeLimit(.minutes(30))) struct LiveModel {
    @Test func setsUpAndNeverShowsTheFirstPageAgain() async throws {
        try await Live.run(engine: false) { live in
            guard case .welcome = live.model.screen else { return #expect(Bool(false), "\(live.model.screen)") }
            await live.model.setUpEngine()
            var screens: [AppModel.Screen] = []
            try await live.until("the empty library") {
                if screens.last != live.model.screen { screens.append(live.model.screen) }
                return live.model.screen == .empty
            }
            #expect(screens.dropLast().allSatisfy { if case .settingUp = $0 { true } else { false } }, "\(screens)")
        }
    }

    @Test func aWholeLife() async throws {
        try await Live.run { live in
            let model = live.model
            let file = try live.home.program("Paint Setup.exe", .installs(["Paint": .runsUntilStopped], after: 300))
            let offer = try await live.offer(file)
            #expect(offer.action == .install)
            #expect(model.library.programs.isEmpty, "looking at a file adds nothing")
            await model.accept(offer, bottle: nil, showInstaller: true)
            #expect(model.selectedJob?.phase.isActive == true)
            #expect(model.screen == .library)
            try await live.until("the program") { model.selectedProgram != nil }
            let paint = try #require(model.selectedProgram)
            #expect(paint.name == "Paint")
            #expect(paint.state == .idle)
            #expect(model.shownJobs.isEmpty)
            #expect(live.desktop.actions.contains(.announce("Paint is ready")))

            await model.open(paint)
            #expect(try live.program(paint.id).isBusy)
            try await live.until("its session") { try live.program(paint.id).lastOpened != nil }
            await model.stop(paint)
            #expect(try live.program(paint.id).state == .idle)
            #expect(try live.program(paint.id).problem == nil, "a wanted end is not a problem")

            await model.rename(paint, to: "Drawing")
            #expect(try live.program(paint.id).name == "Drawing")
            await model.duplicate(paint)
            let copy = try #require(model.library.programs.first { $0.id != paint.id })
            #expect(copy.name == "Drawing copy")
            #expect(copy.bottle != paint.bottle)

            await model.delete(copy)
            #expect(model.library.programs.map(\.id) == [paint.id])
            await model.delete(paint)
            #expect(model.screen == .empty)
            #expect(model.failure == nil)
        }
    }

    @Test func openKeepsTheProgramAndStartsIt() async throws {
        try await Live.run { live in
            let file = try live.home.program("Counter/Counter.exe", .runsUntilStopped, windows: false)
            let offer = try await live.offer(file)
            #expect(offer.action == .open)
            await live.model.accept(offer, bottle: nil, showInstaller: false)
            try await live.until("it runs") { live.model.selectedProgram?.state == .running }
            let counter = try #require(live.model.selectedProgram)
            await live.model.stop(counter)
            #expect(try live.program(counter.id).state == .idle)
        }
    }

    @Test func aProblemIsShownAndFixed() async throws {
        try await Live.run { live in
            let model = live.model
            let file = try live.home.program("Broken Setup.exe", .installs(["Broken": Behaviour(crash: true)]))
            let broken = try await live.install(file)
            model.selection = nil
            model.showsDetails = false
            await model.open(broken)
            try await live.until("the problem") { model.selection == broken.id && model.showsDetails }
            let problem = try #require(try live.program(broken.id).problem)
            #expect(live.desktop.actions.contains(.activate))
            #expect(problem.actions.contains(.tryFix))

            await model.run(.showLog, of: problem, about: .program(broken.id))
            guard case .openLog(let log)? = live.desktop.actions.last else { return #expect(Bool(false), "no log") }
            let text = try String(contentsOfFile: log, encoding: .utf8)
            #expect(!text.isEmpty && !text.contains(NSUserName()) && log != problem.logPath)
            await model.run(.copyReport, of: problem, about: .program(broken.id))
            guard case .report(let report)? = model.sheet else { return #expect(Bool(false), "no report") }
            #expect(report.text.contains("Broken"))
            model.sheet = nil

            await model.run(.tryFix, of: problem, about: .program(broken.id))
            guard case .fix(_, let fix?, _)? = model.sheet else { return #expect(Bool(false), "no fix") }
            await model.apply(fix, to: broken)
            #expect(model.fixStage == .applied)
            #expect(try live.program(broken.id).fixes == [fix.title])
            await model.undoFixes(of: broken)
            #expect(try live.program(broken.id).fixes.isEmpty)
            model.sheet = nil

            await model.acknowledge(broken)
            #expect(try live.program(broken.id).problem == nil)
        }
    }

    @Test func filesAndFolders() async throws {
        try await Live.run { live in
            let model = live.model
            let editor = try await live.install(try live.home.program("Editor Setup.exe", .installs(["Editor": .runsUntilStopped])))
            let letter = try live.home.document("letter.txt", in: "Letters")
            await model.open(letter, with: editor)
            #expect(model.sheet == .access(editor, file: letter))
            await model.openCopy(of: letter, with: editor)
            #expect(model.failure == nil)
            let copy = URL(filePath: try live.program(editor.id).filesPath).appending(path: "Documents/letter.txt")
            #expect(FileManager.default.fileExists(atPath: copy.path))
            try await live.until("the session") { try live.program(editor.id).lastOpened != nil }

            // It runs: the folder is added, it stops and opens the file itself.
            await model.addFolder(of: letter, writable: false, to: editor)
            #expect(model.failure == nil)
            #expect(try live.program(editor.id).folders.map(\.path) == [Format.folder(of: letter)])
            #expect(try live.program(editor.id).isBusy)
            #expect(try !live.program(editor.id).restartNeeded)
            try await live.until("the new session") { try live.program(editor.id).isBusy }

            let shared = try live.program(editor.id)
            await model.remove(shared.folders[0], from: shared)
            #expect(try live.program(editor.id).folders.isEmpty)
            // One that has got far enough by then has to start again to see the change, which is asked about.
            #expect([nil, "restart"].contains(model.failure?.message.code))
            model.failure = nil
            await model.stop(editor)

            live.desktop.folder = live.home.folder.path
            await model.addFolder(to: editor)
            #expect(model.failure?.message.code == "folder-refused")
        }
    }

    @Test func settingsAreKept() async throws {
        try await Live.run { live in
            let model = live.model
            let game = try await live.install(try live.home.program("Game Setup.exe", .installs(["Game": .runsUntilStopped])))
            for on in [false, true, false] { Task { await model.setHighResolution(on, for: game) } }
            await Task.yield()
            var settings = game.settings
            settings.highResolution = false
            settings.arguments = "-window \"two words\""
            settings.environment = ["LEVEL=3"]
            settings.maths = "exact"
            await model.save(settings, for: game)
            #expect(try live.program(game.id).settings == settings)
            settings.environment = ["=bad"]
            await model.save(settings, for: game)
            #expect(model.failure != nil)
            #expect(try live.program(game.id).settings.environment == ["LEVEL=3"])
        }
    }

    @Test func undoGoesBackToTheInstallBefore() async throws {
        try await Live.run { live in
            let model = live.model
            let first = try await live.install(try live.home.program("One Setup.exe", .installs(["One": .runsUntilStopped])))
            #expect(!first.canUndoInstall)
            let file = try live.home.program("Two Setup.exe", .installs(["Two": .runsUntilStopped]))
            _ = try await live.install(file, into: first.bottle)
            #expect(Set(model.library.programs.map(\.name)) == ["One", "Two"])
            await model.undoInstall(of: try live.program(first.id))
            #expect(model.library.programs.map(\.name) == ["One"])
            #expect(model.failure == nil)
        }
    }

    @Test func cancelPutsEverythingBack() async throws {
        try await Live.run { live in
            let model = live.model
            let file = try live.home.program("Slow Setup.exe", .installs(["Slow": .runsUntilStopped], after: 60_000))
            await model.accept(try await live.offer(file), bottle: nil, showInstaller: true)
            try await live.until("the installer runs") { model.selectedJob?.phase == .installing }
            await model.cancel(try #require(model.selectedJob))
            #expect(model.selectedJob?.canCancel != true)
            try await live.until("it is over") { model.shownJobs.isEmpty }
            #expect(model.selection == nil)
            #expect(model.screen == .empty)
            #expect(model.failure == nil)
        }
    }

    @Test func aFailedInstallIsTriedAgain() async throws {
        try await Live.run { live in
            let model = live.model
            let file = try live.home.program("Odd Setup.exe", Behaviour(exit: 1603))
            await model.accept(try await live.offer(file), bottle: nil, showInstaller: true)
            try await live.until("it fails") { model.selectedJob?.phase == .failed }
            let failed = try #require(model.selectedJob)
            let message = try #require(failed.message)
            #expect(message.code == "installer-failed")
            // The person got a better file under the same name.
            try live.home.program("Odd Setup.exe", .installs(["Odd": .runsUntilStopped]))
            await model.run(.retry, of: message, about: .job(failed.id))
            try await live.until("the program") { model.selectedProgram?.name == "Odd" }
            #expect(model.job(failed.id) == nil)
            #expect(model.shownJobs.isEmpty)
        }
    }

    /// The installer was started without its windows and waits for an answer nobody can give.
    @Test func aRunningInstallStartsAgainWithItsWindows() async throws {
        try await Live.run { live in
            let model = live.model
            let file = try live.home.program("Slow Setup.exe", .installs(["Slow": .runsUntilStopped], after: 60_000))
            await model.accept(try await live.offer(file), bottle: nil, showInstaller: false)
            try await live.until("the installer runs") { model.selectedJob?.phase == .installing }
            let hidden = try #require(model.selectedJob)
            try live.home.program("Slow Setup.exe", .installs(["Slow": .runsUntilStopped]))
            await model.showInstaller(hidden)
            try await live.until("the program") { model.selectedProgram != nil && model.shownJobs.isEmpty }
            #expect(model.library.programs.map(\.name) == ["Slow"])
            #expect(model.failure == nil)
        }
    }

    @Test func aRunningProgramIsStoppedToBeCopied() async throws {
        try await Live.run { live in
            let model = live.model
            let game = try await live.install(try live.home.program("Game Setup.exe", .installs(["Game": .runsUntilStopped])))
            await model.open(game)
            try await live.until("its session") { try live.program(game.id).lastOpened != nil }
            await model.duplicate(game)
            let failure = try #require(model.failure)
            #expect(failure.message.code == "bottle-busy")
            #expect(try live.program(game.id).isBusy, "nothing stops before the answer")
            await model.answer(failure, with: .stopAndContinue)
            #expect(Set(model.library.programs.map(\.name)) == ["Game", "Game copy"])
            #expect(model.failure == nil)
        }
    }

    @Test func anExpansionStopsItsRunningGameOnlyAfterTheAnswer() async throws {
        try await Live.run { live in
            let model = live.model
            let game = try await live.install(try live.home.program("Game Setup.exe", .installs(["Game": .runsUntilStopped])))
            await model.open(game)
            try await live.until("its session") { try live.program(game.id).lastOpened != nil }
            let expansion = try live.home.program("More Setup.exe", .installs(["More": .runsUntilStopped]))
            await model.accept(try await live.offer(expansion), bottle: game.bottle, showInstaller: true)
            try await live.until("the question") { model.shownJobs.first?.phase == .failed }
            let job = try #require(model.shownJobs.first), message = try #require(job.message)
            #expect(message.code == "bottle-busy")
            #expect(try live.program(game.id).isBusy)
            await model.run(.stopAndContinue, of: message, about: .job(job.id))
            try await live.until("the expansion") { model.shownJobs.isEmpty }
            #expect(model.library.programs.first { $0.name == "More" }?.bottle == game.bottle)
            #expect(model.failure == nil)
        }
    }

    @Test func aFailedJobIsDismissed() async throws {
        try await Live.run { live in
            let model = live.model
            let file = try live.home.program("Odd Setup.exe", Behaviour(exit: 1603))
            await model.accept(try await live.offer(file), bottle: nil, showInstaller: true)
            try await live.until("it fails") { model.selectedJob?.phase == .failed }
            await model.dismiss(try #require(model.selectedJob))
            #expect(!model.library.jobs.contains { $0.kind == .install })
            #expect(model.selection == nil)
            #expect(model.screen == .empty)
        }
    }

    @Test func asksWhichProgramStartsAFolder() async throws {
        try await Live.run { live in
            let model = live.model
            for name in ["Alpha", "Beta"] { try live.home.program("\(name).exe", .runsUntilStopped, windows: false, in: "Tools") }
            let folder = live.home.folder.appending(path: "home/Tools").path
            model.add([folder])
            try await live.until("the question") { if case .choose? = model.sheet { true } else { false } }
            guard case .choose(let job)? = model.sheet else { return }
            #expect(Set(job.choices.map(\.name)) == ["Alpha.exe", "Beta.exe"])
            await model.choose(try #require(job.choices.first { $0.name == "Beta.exe" }), for: job)
            try await live.until("it runs") { model.selectedProgram?.state == .running }
            await model.stop(try #require(model.selectedProgram))

            let tools = try #require(model.selectedProgram)
            await model.askForStartFile(of: tools)
            guard case .startFile(_, let files)? = model.sheet else { return #expect(Bool(false), "no list") }
            #expect(files.first(where: tools.isStarted)?.name == "Beta.exe")
            await model.start(tools, with: try #require(files.first { $0.name == "Alpha.exe" }).path)
            #expect(try live.program(tools.id).mainFile.map(Format.fileName) == "Alpha.exe")
            #expect(model.failure == nil)
        }
    }

    @Test func aFileIsGivenToAProgramAndTakenBack() async throws {
        try await Live.run { live in
            let model = live.model
            try live.home.program("Alpha.exe", .runsUntilStopped, windows: false, in: "Tools")
            model.add([live.home.folder.appending(path: "home/Tools/Alpha.exe").path])
            guard case .add(let offer)? = try await live.sheet() else { return #expect(Bool(false), "no question") }
            await model.accept(offer, bottle: nil, showInstaller: false)
            try await live.until("it runs") { model.selectedProgram?.state == .running }
            let program = try #require(model.selectedProgram)
            await model.stop(program)

            @MainActor func give(_ files: [String]) async throws {
                await model.give(files, to: program)
                if case .belongs(let dropped)? = model.sheet { await model.answer(dropped, belongs: true) }
            }
            let levels = try ["levels.pak", "cars.pak"].map { try live.home.document($0, in: "Downloads") }
            try await give(levels)
            try await live.until("it is there") { model.program(program.id)?.additions.count == 1 }
            #expect(model.cards.count == 1 && model.failure == nil)

            let notes = URL(filePath: try live.home.document("Read Me.txt", in: "Downloads/Notes")).deletingLastPathComponent().path
            for (files, words) in [
                (levels, "Alpha already has these files. Nothing was changed."), ([notes], "There is nothing in “Notes” that belongs to Alpha."),
            ] {
                try await give(files)
                try await live.until("the calm line") { model.note?.text == words }
                #expect(model.failure == nil && model.cards.count == 1 && model.program(program.id)?.additions.count == 1)
                model.note = nil
                try await live.until("its message is gone") { model.library.jobs.allSatisfy { $0.message == nil } }
            }

            await model.removeAdditions(try live.program(program.id).additions.map(\.id), from: program)
            #expect(try live.program(program.id).additions.isEmpty)
            #expect(model.failure == nil)

            await model.delete(program)
            #expect(model.library.programs.isEmpty && model.failure == nil && model.sheet == nil)
        }
    }

    /// Everything of a program goes, except the copy that somebody made and the file that it came from. The copy comes back.
    @Test func savesSurviveOnlyInTheCopy() async throws {
        try await Live.run { live in
            let model = live.model, files = FileManager.default
            let download = try live.home.program("Paint Setup.exe", .installs(["Paint": .runsUntilStopped]))
            let paint = try await live.install(download)
            let letter = URL(filePath: paint.filesPath).appending(path: "Documents/letter.txt")
            try files.createDirectory(at: letter.deletingLastPathComponent(), withIntermediateDirectories: true)
            try Data("Dear reader".utf8).write(to: letter)
            let desktop = live.home.folder.appending(path: "home/Desktop")
            try files.createDirectory(at: desktop, withIntermediateDirectories: true)
            live.desktop.folder = desktop.path

            await model.askToDelete(paint)
            guard case .found(let offer) = await model.beforeDelete(paint) else { return #expect(Bool(false), "it is not known what goes") }
            #expect(offer.name == "Paint" && offer.programs.isEmpty && !offer.running && offer.games == nil)
            #expect(offer.documents?.count == 1 && offer.copyBytes >= 11)
            let parts = offer.savesBytes + (offer.documents?.bytes ?? 0) + offer.programBytes
            #expect(offer.totalBytes == parts, "what the window lists is all of it")
            await model.copySaves(of: paint)
            guard case .delete(_, .asked(copy: let copy?))? = model.sheet else { return #expect(Bool(false), "\(String(describing: model.failure))") }
            await model.delete(paint)
            #expect(model.library.programs.isEmpty && model.sheet == nil && model.failure == nil)
            #expect(!files.fileExists(atPath: paint.filesPath), "nothing stays")
            #expect(files.fileExists(atPath: download) && files.fileExists(atPath: copy))

            model.add([copy])
            try await live.until("what to add first") { model.failure?.message.title == "Add “Paint” first" }
            model.failure = nil

            let again = try await live.install(download)
            #expect(!files.fileExists(atPath: URL(filePath: again.filesPath).appending(path: "Documents/letter.txt").path))
            model.add([copy])
            guard case .savesBack(let program, let found)? = try await live.sheet() else { return #expect(Bool(false), "no question") }
            #expect(program.id == again.id && found.name == "Paint")
            await model.bringBack(found, to: program)
            #expect(model.failure == nil && model.note?.text.hasPrefix("The saves of Paint are back.") == true)
            let back = try String(contentsOf: URL(filePath: again.filesPath).appending(path: "Documents/letter.txt"), encoding: .utf8)
            #expect(back == "Dear reader")
        }
    }

    @Test func twoInstallsAtOnce() async throws {
        try await Live.run { live in
            let model = live.model
            let names = ["East", "West"]
            for name in names {
                let file = try live.home.program("\(name) Setup.exe", .installs([name: .runsUntilStopped], after: 1500))
                await model.accept(try await live.offer(file), bottle: nil, showInstaller: true)
            }
            try await live.until("both at work") { model.runningJobs.filter { $0.phase == .installing }.count == 2 }
            #expect(model.shownJobs.count == 2)
            try await live.until("both programs") { Set(model.library.programs.map(\.name)) == Set(names) && model.runningJobs.isEmpty }
            #expect(model.failure == nil)
        }
    }

    @Test func aFileThatIsNoProgram() async throws {
        try await Live.run { live in
            let file = try live.home.document("letter.txt", in: "Downloads")
            live.model.add([file, "/nowhere/setup.exe"])
            try await live.until("the first") { live.model.sheet != nil }
            guard case .unreadable(file, let message)? = live.model.sheet else { return #expect(Bool(false)) }
            #expect(message.code == "not-a-windows-file")
            live.model.sheet = nil
            try await live.until("the second") { live.model.sheet != nil }
            guard case .unreadable("/nowhere/setup.exe", let other)? = live.model.sheet else { return #expect(Bool(false)) }
            #expect(other.code == "not-found")
        }
    }

    @Test func closingDuringAnInstallLeavesNothing() async throws {
        let home = try LiveHome()
        do {
            let first = Live(home)
            await first.model.start()
            await first.model.setUpEngine()
            try await first.until("the engine is there") { first.model.library.isEngineReady }
            let file = try home.program("Slow Setup.exe", .installs(["Slow": .runsUntilStopped], after: 60_000))
            await first.model.accept(try await first.offer(file), bottle: nil, showInstaller: true)
            try await first.until("the installer runs") { first.model.selectedJob?.phase == .installing }
            let start = ContinuousClock.now
            await first.model.close()
            #expect(ContinuousClock.now - start < .seconds(10))
        }
        try await home.isFree()

        // The next start of the app.
        let second = Live(home)
        await second.model.start()
        #expect(second.model.phase == .ready)
        #expect(second.model.library.programs.isEmpty)
        #expect(second.model.library.jobs.isEmpty)
        #expect(second.desktop.actions.isEmpty)
        await second.model.close()
    }

    @Test func aMissingHelperKeepsTheAppFromStarting() async throws {
        let home = try LiveHome()
        // The constructor of the app itself. Beside the test there is no helper.
        let core = LiveCore(connect: { [folder = home.folder.path] in try CoreApi(supportDir: folder, sink: $0) })
        let model = AppModel(core: core, desktop: DemoDesktop())
        await model.start()
        guard case .cannotStart(let message) = model.screen else { return #expect(Bool(false), "\(model.screen)") }
        #expect(message.code == "app-incomplete")

        let copy = DemoDesktop()
        await AppModel(core: LiveCore(connect: { [folder = home.folder.path] in try CoreApi(supportDir: folder, sink: $0) }), desktop: copy).start()
        #expect(copy.actions == [.activateOtherCopy, .quit])
        await model.close()
    }
}
