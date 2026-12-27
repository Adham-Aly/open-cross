import CoreBindings
import Foundation
import Testing

@testable import OpenCrossKit

private let nothing = Library(engine: Demo.noEngine, programs: [], jobs: [])

@MainActor @Suite struct Pages {
    @Test func followTheState() async {
        #expect(await Fixture(nothing).model.screen == .welcome(downloadBytes: 295_000_000, diskBytes: 2_500_000_000))
        #expect(await Fixture(Demo.library([])).model.screen == .empty)
        #expect(await Fixture().model.screen == .library)

        let running = Demo.job("s", Brand.name, .downloading, kind: .setup)
        #expect(await Fixture(Library(engine: Demo.noEngine, programs: [], jobs: [running])).model.screen == .settingUp(running))
        let failed = Demo.job("s", Brand.name, .failed, kind: .setup, message: Demo.downloadFailed)
        #expect(
            await Fixture(Library(engine: Demo.noEngine, programs: [], jobs: [failed])).model.screen
                == .setupFailed(Demo.downloadFailed, .job("s")))
        let broken = Demo.message("engine-damaged", "", "", [.retry])
        #expect(
            await Fixture(Library(engine: .broken(message: broken), programs: [], jobs: [])).model.screen
                == .setupFailed(broken, .engine))
    }

    @Test func anEngineThatIsThereAlreadyNeedsNoDownload() async {
        let library = Library(engine: .missing(downloadBytes: 0, diskBytes: 2_500_000_000), programs: [], jobs: [])
        #expect(await Fixture(library).model.screen == .welcome(downloadBytes: 0, diskBytes: 2_500_000_000))
        #expect(Strings.Panel.setupDetail(download: 0, disk: 2_500_000_000).hasPrefix("Everything needed is already on this Mac."))
    }

    @Test func aLibraryWithOnlyAFailedJobIsNotEmpty() async {
        let failed = Demo.job("j", "Paint", .failed, message: Demo.installerFailed("Paint"))
        #expect(await Fixture(Demo.library([], jobs: [failed])).model.screen == .library)
        #expect(await Fixture(Demo.library([], jobs: [Demo.job("j", "Paint", .done)])).model.screen == .empty)
    }

    @Test func startCanFailAndBeTriedAgain() async {
        let core = RecordingCore()
        core.refuse("startup", "bad-data", actions: [.retry])
        let model = AppModel(core: core, desktop: DemoDesktop())
        #expect(model.screen == .starting)
        await model.start()
        guard case .cannotStart(let message) = model.screen else { return #expect(Bool(false), "\(model.screen)") }
        #expect(message.code == "bad-data")
        await model.start()
        #expect(model.screen == .library)
    }

    @Test func aFailedStartIsNoDeadEnd() async throws {
        let core = RecordingCore()
        core.refuse("startup", "app-incomplete", actions: [.retry, .copyReport])
        let desktop = DemoDesktop()
        let model = AppModel(core: core, desktop: desktop)
        await model.start()
        let interface = Interface(model)
        try await interface.press(Strings.title(of: .copyReport))
        try await interface.press(Strings.Report.copy)
        try await interface.waitFor("the word that it is copied") { interface.words.contains(Strings.Report.copied) }
        guard case .copy(let report)? = desktop.actions.first(where: { if case .copy = $0 { true } else { false } }) else {
            return #expect(Bool(false), "\(desktop.actions)")
        }
        #expect(report.contains("(app-incomplete)") && report.contains(Brand.version) && report.contains("macOS"))
        #expect(!report.contains(NSUserName()))
        try await interface.press(Strings.title(of: .retry))
        await eventually { model.screen == .library }
    }

    @Test func aMacThatIsTooOldLeadsToItsUpdate() async throws {
        let core = RecordingCore()
        core.refuse("startup", "mac-too-old", actions: [.updateMac, .dismiss])
        let desktop = DemoDesktop()
        let model = AppModel(core: core, desktop: desktop)
        await model.start()
        let interface = Interface(model)
        try await interface.control(Strings.Shell.quit)
        try await interface.press(Strings.title(of: .updateMac))
        await eventually { desktop.actions == [.openSoftwareUpdate] }
    }

    @Test func aSecondCopyHandsOver() async {
        let core = RecordingCore()
        let desktop = DemoDesktop()
        core.refuse("startup", "already-running")
        await AppModel(core: core, desktop: desktop).start()
        #expect(desktop.actions == [.activateOtherCopy, .quit])
    }

    @Test func aTranslocatedCopyNeverTouchesTheCore() async {
        let core = RecordingCore()
        let model = AppModel(core: core, desktop: DemoDesktop(), isTranslocated: true)
        await model.start()
        model.add(["/a/setup.exe"])
        #expect(model.screen == .moveToApplications)
        #expect(core.calls.isEmpty)
    }

    @Test func manyChangesLeadToFewReadings() async {
        let fixture = await Fixture()
        async let first: Void = fixture.model.refresh()
        async let second: Void = fixture.model.refresh()
        async let third: Void = fixture.model.refresh()
        _ = await (first, second, third)
        #expect(fixture.model.library == (try? await fixture.core.demo.library()))
    }
}

@MainActor @Suite struct Alerts {
    private func failure(_ code: String, _ subject: Subject = .app) -> Failure {
        Failure(message: Demo.message(code, code, "", [.retry]), subject: subject, again: nil)
    }

    @Test func comeOneAfterAnother() async throws {
        let model = await Fixture().model
        for code in ["a", "b", "a"] { model.tell(failure(code)) }
        #expect(model.failure?.message.code == "a")
        await model.answer(try #require(model.failure), with: .dismiss)
        await eventually { model.failure?.message.code == "b" }
        await model.answer(try #require(model.failure), with: .dismiss)
        for _ in 0..<10 { await Task.yield() }
        #expect(model.failure == nil, "the same failure twice is one alert")
    }

    @Test func canAlwaysBeClosed() async {
        let model = await Fixture().model
        #expect(model.buttons(for: failure("disk-full")).map(\.action) == [.dismiss])
        let again = Failure(message: Demo.message("disk-full", "", "", [.retry]), subject: .app, again: {})
        #expect(model.buttons(for: again).map(\.action) == [.retry, .dismiss])
    }

    @Test func buttonsOfWhatIsGoneAreGone() async {
        let model = await Fixture().model
        for subject in [Subject.program("gone"), .job("gone")] {
            let message = Demo.message("not-found", "", "", [.removeProgram, .retry, .showLog, .dismiss])
            #expect(model.buttons(for: message, about: subject).map(\.action) == [.dismiss], "\(subject)")
        }
    }

    @Test func anUnreadableLibraryIsToldOnce() async {
        let fixture = await Fixture()
        fixture.core.refuse("library", "bad-data")
        async let first: Void = fixture.model.refresh()
        async let second: Void = fixture.model.refresh()
        _ = await (first, second)
        #expect(fixture.model.failure?.message.code == "bad-data")
        await fixture.model.answer(fixture.model.failure!, with: .dismiss)
        for _ in 0..<10 { await Task.yield() }
        #expect(fixture.model.failure == nil)
        #expect(fixture.model.library == Demo.library())
    }
}

@MainActor @Suite struct SettingUp {
    @Test func downloadsAndThenShowsTheEmptyLibrary() async {
        let fixture = await Fixture(nothing)
        await fixture.model.setUpEngine()
        await eventually { fixture.model.screen == .empty }
        #expect(fixture.core.calls.contains("setUpEngine nil"))
    }

    @Test func takesALocalFile() async {
        let fixture = await Fixture(nothing)
        fixture.desktop.file = "/Volumes/USB/engine.tar.xz"
        await fixture.model.setUpEngineFromFile()
        #expect(fixture.core.calls.contains("setUpEngine /Volumes/USB/engine.tar.xz"))
    }

    /// The window says that it is added as soon as the set-up is done, so nothing is asked again. It does not open by itself.
    @Test func whatWasDroppedBeforeTheSetupIsAddedAfterIt() async {
        let fixture = await Fixture(nothing)
        fixture.model.add(["/d/Ember Rally.exe", "/d/Paint Setup.exe"])
        #expect(fixture.model.sheet == nil && !fixture.core.calls.contains { $0.hasPrefix("setUpEngine") })
        await fixture.model.setUpEngine()
        await eventually { Set(fixture.model.library.programs.map(\.name)) == ["Ember Rally", "Paint Setup"] }
        #expect(fixture.model.sheet == nil)
        #expect(!fixture.core.calls.contains { $0.hasPrefix("openProgram") })
    }

    @Test func whatNeedsAnAnswerIsAskedAboutAfterTheSetup() async {
        let fixture = await Fixture(nothing)
        fixture.model.add(["/d/lone.exe", "/d/redist.exe"])
        await fixture.model.setUpEngine()
        await eventually { if case .add(let offer)? = fixture.model.sheet { !offer.missing.isEmpty } else { false } }
        fixture.model.sheet = nil
        await eventually { if case .components? = fixture.model.sheet { true } else { false } }
        #expect(!fixture.core.calls.contains { $0.hasPrefix("install") })
    }

    @Test func aFileOpenedWhileTheAppStartsIsAskedAbout() async {
        let core = RecordingCore()
        let model = AppModel(core: core, desktop: DemoDesktop())
        model.add(["/d/Paint Setup.exe"])
        await model.start()
        await eventually { if case .add? = model.sheet { true } else { false } }
    }

    @Test func actionsOfAFailedDownload() async throws {
        let failed = Demo.job("s", Brand.name, .failed, kind: .setup, message: Demo.downloadFailed)
        let library = Library(engine: Demo.noEngine, programs: [], jobs: [failed])
        let fixture = await Fixture(library)
        #expect(fixture.model.buttons(for: Demo.downloadFailed, about: .job("s")).map(\.action) == [.retry, .useLocalFile, .copyReport])
        let interface = Interface(fixture.model)
        try await interface.press(Strings.title(of: .copyReport))
        try await interface.press(Strings.Report.copy)
        try await interface.waitFor("the word that it is copied") { interface.words.contains(Strings.Report.copied) }
        fixture.desktop.file = "/e.tar.xz"
        await fixture.model.run(.useLocalFile, of: Demo.downloadFailed, about: .job("s"))
        #expect(fixture.core.calls.last == "retry s localFile(path: \"/e.tar.xz\")")

        let broken = await Fixture(Library(engine: .broken(message: Demo.downloadFailed), programs: [], jobs: []))
        await broken.model.run(.retry, of: Demo.downloadFailed, about: .engine)
        #expect(broken.core.calls.last == "setUpEngine nil")
    }
}

@MainActor @Suite struct Adding {
    private func offer(_ model: AppModel) async -> Offer? {
        await eventually { if case .add? = model.sheet { true } else { false } }
        if case .add(let offer)? = model.sheet { return offer }
        return nil
    }

    @Test func anInstallerBecomesAProgram() async throws {
        let fixture = await Fixture()
        await fixture.model.chooseProgramsToAdd(.installer)
        let offer = try #require(await offer(fixture.model))
        #expect(offer.action == .install)
        await fixture.model.accept(offer, bottle: nil, showInstaller: true)
        #expect(fixture.model.sheet == nil)
        #expect(fixture.core.calls.last == "install /Users/you/Downloads/Paint Setup.exe nil true")
        await eventually { fixture.model.selectedProgram?.name == "Paint Setup" }
        #expect(fixture.model.shownJobs.isEmpty)
        #expect(!fixture.core.calls.contains { $0.hasPrefix("openProgram") })
    }

    @Test func openAlsoOpensTheProgram() async throws {
        let fixture = await Fixture()
        fixture.model.add(["/d/putty.exe"])
        let offer = try #require(await offer(fixture.model))
        #expect(offer.action == .open)
        await fixture.model.accept(offer, bottle: nil, showInstaller: false)
        await eventually { fixture.model.selectedProgram?.state == .running }
        #expect(fixture.core.calls.filter { $0.hasPrefix("openProgram") }.count == 1)
    }

    @Test func severalFilesAskOneAfterAnother() async throws {
        let fixture = await Fixture()
        fixture.model.add(["/d/A Setup.exe", "/d/B Setup.exe"])
        #expect(try #require(await offer(fixture.model)).title == "A Setup")
        fixture.model.sheet = nil
        #expect(try #require(await offer(fixture.model)).title == "B Setup")
        fixture.model.sheet = nil
        #expect(fixture.model.sheet == nil)
    }

    @Test func aFileWaitsForAnotherSheet() async throws {
        let fixture = await Fixture()
        fixture.model.sheet = .rename(Demo.notepad)
        fixture.model.add(["/d/A Setup.exe"])
        #expect(!fixture.core.calls.contains { $0.hasPrefix("inspect") })
        fixture.model.sheet = nil
        #expect(await offer(fixture.model)?.title == "A Setup")
    }

    @Test func aRefusedFileSaysWhyAndTheNextOneFollows() async throws {
        let fixture = await Fixture()
        fixture.model.add(["/d/broken.exe", "/d/B Setup.exe"])
        await eventually { fixture.model.sheet != nil }
        guard case .unreadable("/d/broken.exe", let message)? = fixture.model.sheet else {
            return #expect(Bool(false), "\(String(describing: fixture.model.sheet))")
        }
        #expect(message.code == "not-a-windows-file")
        #expect(fixture.model.failure == nil)
        fixture.model.readAgain("/d/broken.exe")
        await eventually { fixture.model.sheet == .unreadable(file: "/d/broken.exe", message) }
        #expect(fixture.core.calls.filter { $0.hasPrefix("inspect") } == ["inspect /d/broken.exe", "inspect /d/broken.exe"])
        fixture.model.sheet = nil
        #expect(await offer(fixture.model)?.title == "B Setup")
    }

    @Test func aGameOfSteamIsShownWhereItIs() async {
        let model = await Fixture().model
        await model.take(.install(app: 440))
        #expect(model.selection == Demo.steam.id)
        #expect(model.program(Demo.steam.id)?.isBusy == true)
        await model.take(.open(program: "game"))
        #expect(model.selection == "game")
        #expect(model.failure == nil)
    }

    @Test func steamIsAddedOnce() async {
        let fixture = await Fixture(Demo.library([]))
        await fixture.model.addSteam()
        await eventually { fixture.model.steam != nil }
        #expect(fixture.core.calls.last == "addSteam nil")
        fixture.model.selection = nil
        await fixture.model.addSteam()
        #expect(fixture.model.selection == Demo.steam.id)
        #expect(fixture.core.calls.filter { $0.hasPrefix("addSteam") }.count == 1)
    }

    @Test func anUpdateOfARunningProgramStopsItWhenAsked() async throws {
        let fixture = await Fixture()
        fixture.core.refuse("install", "bottle-busy", actions: [.stopAndContinue, .dismiss])
        await fixture.model.accept(Demo.offer("Notepad++", .install), bottle: "bottle-notepad", showInstaller: false)
        let failure = try #require(fixture.model.failure)
        #expect(fixture.model.buttons(for: failure).map(\.action) == [.stopAndContinue, .dismiss])
        await fixture.model.answer(failure, with: .stopAndContinue)
        #expect(fixture.core.calls.suffix(2) == ["stop notepad", "install /Users/you/Downloads/Notepad++.exe bottle-notepad false"])
        await eventually { fixture.model.program("notepad")?.canUndoInstall == true }
    }
}
