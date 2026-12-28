import CoreBindings
import Testing

@testable import OpenCrossKit

@MainActor @Suite struct Jobs {
    private static let failed = Demo.job("j", "Paint", .failed, message: Demo.installerFailed("Paint"))

    @Test(arguments: [
        (UiAction.retry, "retry j same"), (.showInstaller, "retry j showInstaller"), (.stopAndContinue, "retry j stopFirst"),
        (.useLocalFile, "retry j localFile(path: \"/f.exe\")"), (.removeProgram, "dismissJob j"), (.dismiss, "dismissJob j"),
        (.showLog, "logPath j"), (.copyReport, "report j"),
    ])
    func messageActions(action: UiAction, call: String) async {
        let fixture = await Fixture(Demo.library(jobs: [Self.failed]))
        fixture.desktop.file = "/f.exe"
        let message = Demo.message("installer-failed", "", "", [action])
        #expect(fixture.model.buttons(for: message, about: .job("j")).map(\.action) == [action])
        await fixture.model.run(action, of: message, about: .job("j"))
        #expect(fixture.core.calls.last == call)
        #expect(fixture.model.failure == nil)
    }

    @Test func actionsWithoutACallHaveNoButton() async {
        let fixture = await Fixture(Demo.library(jobs: [Self.failed]))
        let message = Demo.message("x", "", "", [.chooseProgram, .tryFix, .addFolder, .openCopy, .dismiss])
        #expect(fixture.model.buttons(for: message, about: .job("j")).map(\.action) == [.dismiss])
    }

    @Test func ofALogNamedInTheMessageACopyIsOpened() async {
        let fixture = await Fixture()
        var message = Demo.message("engine-blocked", "", "", [.showLog, .dismiss])
        #expect(fixture.model.buttons(for: message, about: .engine).map(\.action) == [.dismiss])
        message.logPath = "/logs/engine.log"
        #expect(fixture.model.buttons(for: message, about: .engine).map(\.action) == [.showLog, .dismiss])
        await fixture.model.run(.showLog, of: message, about: .engine)
        #expect(fixture.core.calls.last == "logToShow /logs/engine.log")
        #expect(fixture.desktop.actions == [.openLog("/logs/engine.log")])
    }

    @Test func aFailureIsShownAndTryingAgainReplacesIt() async throws {
        let fixture = await Fixture()
        fixture.desktop.isActive = false
        await fixture.model.accept(Demo.offer("failing Setup", .install), bottle: nil, showInstaller: false)
        await eventually { fixture.model.shownJobs.first?.phase == .failed }
        let job = try #require(fixture.model.selectedJob)
        #expect(fixture.model.showsDetails)
        #expect(fixture.desktop.actions.contains(.notify("failing Setup could not be installed")))
        await fixture.model.retry(job, with: .same)
        #expect(fixture.model.job(job.id) == nil)
        await eventually { fixture.model.selectedProgram?.name == "failing Setup" }
        #expect(fixture.model.shownJobs.isEmpty)
        #expect(fixture.desktop.actions.contains(.notify("failing Setup is ready")))
    }

    @Test func aJobThatNeedsAChoiceAsksAndGoesOn() async throws {
        let fixture = await Fixture()
        await fixture.model.accept(Demo.offer("choose me", .open), bottle: nil, showInstaller: false)
        await eventually { if case .choose? = fixture.model.sheet { true } else { false } }
        let job = try #require(fixture.model.selectedJob)
        #expect(job.needsAnswer)
        await fixture.model.choose(Demo.choices[1], for: job)
        #expect(fixture.core.calls.contains("choosePrograms \(job.id) Game/Editor/Editor.exe"))
        await eventually { fixture.model.selectedProgram?.state == .running }
        #expect(fixture.model.sheet == nil)
    }

    @Test func newsOfAJobCountsOnceWhicheverWayItComes() async throws {
        let fixture = await Fixture()
        fixture.desktop.isActive = false
        let id = try await fixture.core.demo.install(path: "/d/choose me.exe", bottle: nil, showInstaller: false)
        await fixture.model.refresh()
        #expect(fixture.model.sheet == fixture.model.job(id).map(AppModel.Sheet.choose))
        fixture.model.sheet = nil
        fixture.core.send(.job(job: try #require(fixture.model.job(id))))
        await fixture.model.refresh()
        #expect(fixture.model.sheet == nil)
    }

    @Test func givingUpTheChoiceCancelsTheJob() async throws {
        let fixture = await Fixture()
        await fixture.model.accept(Demo.offer("choose me", .install), bottle: nil, showInstaller: false)
        await eventually { if case .choose? = fixture.model.sheet { true } else { false } }
        let job = try #require(fixture.model.selectedJob)
        await fixture.model.cancelChoice(for: job)
        #expect(fixture.core.calls.last == "cancel \(job.id)")
        await eventually { fixture.model.shownJobs.isEmpty }
        #expect(fixture.model.selection == nil)
        #expect(fixture.model.failure == nil)
    }

    @Test func aQuietInstallerAsksEveryTenMinutes() async {
        var job = Demo.job("j", "Paint", .installing)
        job.quietMinutes = 9
        let fixture = await Fixture(Demo.library(jobs: [job]))
        #expect(!fixture.model.seemsStuck(job))
        job.quietMinutes = 10
        #expect(fixture.model.seemsStuck(job))
        fixture.model.keepWaiting(job)
        job.quietMinutes = 19
        #expect(!fixture.model.seemsStuck(job))
        job.quietMinutes = 20
        #expect(fixture.model.seemsStuck(job))
        job.installerVisible = true
        #expect(!fixture.model.seemsStuck(job))
        await fixture.model.showInstaller(job)
        #expect(fixture.core.calls.last == "retry j showInstaller")
    }

    @Test func anInstallerThatWentOnIsAskedAboutAfterTenMoreMinutes() async {
        let fixture = await Fixture()
        var job = Demo.job("j", "Paint", .installing)
        func report(_ minutes: UInt32) async {
            job.quietMinutes = minutes
            await fixture.core.demo.publish(job)
            await eventually { fixture.model.job("j")?.quietMinutes == minutes }
        }
        await report(12)
        fixture.model.keepWaiting(job)
        await report(0)
        await report(10)
        #expect(fixture.model.seemsStuck(job))
    }

    @Test func progressOfAllJobs() async {
        let jobs = [
            Demo.job("a", "A", .installing, fraction: 0.5), Demo.job("b", "B", .downloading, fraction: 0.1),
            Demo.job("c", "C", .waiting), Self.failed,
        ]
        let fixture = await Fixture(Demo.library(jobs: jobs))
        #expect(fixture.model.runningJobs.map(\.id) == ["a", "b", "c"])
        #expect(fixture.model.overallProgress == 0.3)
        for job in jobs { await fixture.model.cancel(job) }
        #expect(fixture.model.overallProgress == nil)
    }

    @Test func aRemarkOfAFinishedJobIsShown() async throws {
        let fixture = await Fixture()
        var job = Demo.job("j", "Scanner", .done, message: Demo.message("needs-driver", "This needs a Windows driver", "", [.dismiss]))
        job.added = ["notepad"]
        await fixture.core.demo.publish(job)
        await eventually { fixture.model.failure != nil }
        let remark = try #require(fixture.model.failure)
        #expect(remark.message.code == "needs-driver")
        #expect(fixture.model.buttons(for: remark).map(\.action) == [.dismiss])
        #expect(fixture.desktop.actions.contains(.announce("Scanner is ready")))
    }

    @Test func aJobThatEndsTakesItsQuestionAway() async throws {
        let fixture = await Fixture()
        await fixture.model.accept(Demo.offer("choose me", .install), bottle: nil, showInstaller: false)
        await eventually { if case .choose? = fixture.model.sheet { true } else { false } }
        try await fixture.core.demo.cancel(job: try #require(fixture.model.selection))
        await eventually { fixture.model.sheet == nil }
    }

    /// Many jobs report at once while the library is read; what is shown last is what the core says.
    @Test func aStormOfEventsEndsInTheTruth() async {
        let fixture = await Fixture()
        for round in 0..<200 {
            await fixture.core.demo.publish(Demo.job("\(round % 7)", "Job", .installing, fraction: Double(round) / 200))
        }
        for id in 0..<7 { await fixture.core.demo.publish(Demo.job("\(id)", "Job", .cancelled)) }
        await eventually { fixture.model.library.jobs.allSatisfy { $0.phase == .cancelled } && fixture.model.library.jobs.count == 7 }
        #expect(fixture.model.library == (try? await fixture.core.demo.library()))
    }
}

/// After macOS or this app was updated.
@MainActor @Suite struct ANewerEngine {
    @Test func comesWithoutAQuestion() async throws {
        let fixture = await Fixture(Demo.library(Demo.handful))
        let model = fixture.model, interface = Interface(model)
        await fixture.core.demo.publish(Demo.engineUpdate)
        try await interface.waitFor("the line") { interface.words.contains(Strings.Shell.updating) }
        #expect(model.screen == .library && model.canAdd)
        #expect(fixture.desktop.actions.isEmpty, "nobody is told of it")
        #expect(model.awaitedJobs.isEmpty, "the Dock and Quit do not mention it")
        await model.open(Demo.rally)
        #expect(fixture.core.calls.contains("openProgram \(Demo.rally.id)"))
        var done = Demo.engineUpdate
        done.phase = .done
        await fixture.core.demo.publish(done)
        try await interface.waitFor("its end") { !interface.words.contains(Strings.Shell.updating) }
        #expect(!fixture.desktop.actions.contains { if case .announce(let words) = $0 { words.contains("engine") } else { false } })
    }

    @Test(arguments: [Demo.downloadFailed, Demo.message("internal", "Something went wrong", "Try again.", [.showLog, .copyReport, .dismiss])])
    func thatDidNotComeCanBeTriedAgain(reason: UiMessage) async throws {
        let fixture = await Fixture(Demo.library(Demo.handful))
        let model = fixture.model, interface = Interface(model)
        var failed = Demo.engineUpdateFailed
        failed.message = reason
        await fixture.core.demo.publish(failed)
        try await interface.waitFor("the reason") { interface.words.contains("was not updated. \(reason.body)") }
        #expect(model.screen == .library && model.failure == nil)
        model.selection = Demo.rally.id
        try await interface.press(Strings.title(of: .retry))
        try await interface.waitFor("the next try") { !interface.words.contains("was not updated") }
        #expect(fixture.core.calls.contains("retry engine same") && model.selection == Demo.rally.id)
    }

    private func fixture(_ notice: UiMessage, isOpen: Bool = false) async -> Fixture {
        var rally = Demo.rally
        rally.engineNotice = notice
        rally.state = isOpen ? .running : .idle
        let fixture = await Fixture(Demo.library([rally, Demo.lantern]))
        fixture.model.showDetails(of: rally.id)
        return fixture
    }

    /// It goes on with the one from before, says so quietly, and can be tried again.
    @Test func thatAProgramCouldNotGoOnWith() async throws {
        let fixture = await fixture(Demo.staysBehind(Demo.rally.name))
        let model = fixture.model, interface = Interface(model), rally = Demo.rally
        try await interface.waitFor("the message") { interface.words.contains("Ember Rally runs as it did before the update") }
        #expect(!interface.words.contains(Strings.Home.needsAttention) && !interface.words.contains(Strings.LibraryPage.closeMessage))
        #expect(model.canRun(.open, on: rally), "it can still be used")
        fixture.core.hold("moveToNewestEngine")
        try await interface.press(Strings.title(of: .retry))
        try await interface.waitFor("the work") { interface.words.contains(Strings.Program.moving) }
        #expect(!model.canRun(.open, on: rally) && model.canRun(.open, on: Demo.lantern))
        await model.press(rally.id)
        await model.moveToNewestEngine(rally)
        fixture.core.release("moveToNewestEngine")
        await eventually { model.moving.isEmpty }
        #expect(fixture.core.calls == ["startup", "moveToNewestEngine \(rally.id)"], "it was neither opened nor tried twice meanwhile")
        #expect(model.note?.text == "Ember Rally now uses the newer part that runs Windows programs." && model.failure == nil)
        #expect(model.program(rally.id)?.engineNotice == nil)
    }

    @Test func isTriedAgainOnlyAfterAQuestionWhenTheProgramIsOpen() async throws {
        let fixture = await fixture(Demo.staysBehind(Demo.rally.name), isOpen: true)
        let model = fixture.model, rally = try #require(model.program(Demo.rally.id))
        await model.run(.retry, of: try #require(rally.engineNotice), about: .program(rally.id))
        let question = try #require(model.failure)
        #expect(fixture.core.calls == ["startup"] && question.message.body.contains("Unsaved work in it will be lost."))
        #expect(model.buttons(for: question).map(\.title) == ["Close and Try Again", "Cancel"])
        await model.answer(question, with: .stopAndContinue)
        #expect(fixture.core.calls == ["startup", "stop \(rally.id)", "moveToNewestEngine \(rally.id)"])
        #expect(model.program(rally.id)?.engineNotice == nil)
    }

    /// The core has written down why. Any other failure has words of its own.
    @Test(arguments: [("disk-full", "Ember Rally runs as it did before the update"), ("bottle-changing", "bottle-changing")])
    func thatFailsAgainIsTold(code: String, title: String) async throws {
        let notice = Demo.staysBehindFullDisk(Demo.rally.name)
        let fixture = await fixture(notice)
        let model = fixture.model
        fixture.core.refuse("moveToNewestEngine", code)
        await model.moveToNewestEngine(Demo.rally)
        let failure = try #require(model.failure)
        #expect(failure.message.title == title && model.moving.isEmpty && model.note == nil)
        #expect(model.program(Demo.rally.id)?.engineNotice == notice)
        await model.answer(failure, with: .retry)
        let call = "moveToNewestEngine \(Demo.rally.id)"
        #expect(fixture.core.calls == ["startup", call, call])
        #expect(model.failure == nil && model.program(Demo.rally.id)?.engineNotice == nil)
    }

    /// Its folder was shared or copied from there.
    @Test func ofAnotherMacKeepsItsProgramsClosed() async throws {
        var rally = Demo.rally
        rally.problem = Demo.fromNewer(rally.name)
        let fixture = await Fixture(Demo.library([rally]))
        let model = fixture.model, interface = Interface(model)
        for command in ProgramCommand.allCases { #expect(model.canRun(command, on: rally) == [.showFiles, .delete].contains(command)) }
        #expect(model.action(dropping: [DraggedFile(path: "/d/mod.zip")], on: rally) == .add(["/d/mod.zip"], nil), "it takes no files")
        await model.press(.program(rally))
        #expect(model.showsDetails)
        try await interface.waitFor("the reason") { interface.words.contains("Ember Rally comes from a newer Mac") }
        for words in [Strings.LibraryPage.highResolution, Strings.LibraryPage.folders, Strings.LibraryPage.closeMessage] {
            #expect(!interface.words.contains(words))
        }
        #expect(!fixture.core.calls.contains { $0.hasPrefix("openProgram") })
        try await interface.press(Strings.title(of: .updateMac))
        await eventually { fixture.desktop.actions.contains(.openSoftwareUpdate) }
    }
}
