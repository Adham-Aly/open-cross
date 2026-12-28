import CoreBindings
import Foundation
import Testing

@testable import OpenCrossKit

@MainActor @Suite struct UpdateTests {
    @Test func aDevelopmentCopyLeavesThePreferencesOfTheRealAppAlone() {
        #expect(Updates.apply(to: Brand.bundleID, environment: [:]))
        #expect(!Updates.apply(to: Brand.bundleID, environment: ["OPENCROSS_HOME": "/elsewhere"]))
        #expect(Updates.apply(to: "\(Brand.bundleID).test", environment: ["OPENCROSS_HOME": "/elsewhere"]))
        #expect(!Updates.apply(to: nil, environment: [:]))
    }

    @Test func aLibraryAtRestCanBeUpdated() async throws {
        let model = await Fixture(Library(engine: Demo.library().engine, programs: [Demo.notepad], jobs: [])).model
        #expect(!model.isInUse)
        try await model.untilNothingIsInUse()
    }

    @Test func anOpenQuestionAndWhatFollowsItKeepTheAppOpen() async {
        let model = await Fixture(Library(engine: Demo.library().engine, programs: [Demo.notepad], jobs: [])).model
        for sheet in [AppModel.Sheet.delete(Demo.notepad, .deleting), .earlierSaves(Demo.notepad, isWorking: true), .rename(Demo.notepad)] {
            model.sheet = sheet
            #expect(model.isInUse)
            model.sheet = nil
        }
        #expect(!model.isInUse)
        model.failure = Failure(message: Demo.downloadFailed, subject: .app, again: nil)
        #expect(model.isInUse)
        model.failure = nil
        for removal in [AppModel.Removal.measuring, .removing, .done(staying: [])] {
            model.removal = removal
            #expect(model.isInUse)
        }
        #expect(model.inUse.isEmpty && Strings.Update.waitsDetail(model.inUse).hasPrefix("Finish what is open"))
    }

    @Test func workWithoutASheetKeepsTheAppOpen() async throws {
        let fixture = await Fixture(Library(engine: Demo.library().engine, programs: [Demo.notepad], jobs: []))
        let model = fixture.model
        fixture.core.hold("undoInstall")
        let work = Task { await model.undoInstall(of: Demo.notepad) }
        await eventually { fixture.core.calls.contains { $0.hasPrefix("undoInstall") } }
        #expect(model.isInUse && model.sheet == nil && model.inUse.isEmpty)
        fixture.core.release("undoInstall")
        try await model.untilNothingIsInUse()
        await work.value
        #expect(!model.isInUse)
    }

    @Test func waitingCanBeCalledOff() async {
        let model = await Fixture(Library(engine: Demo.library().engine, programs: [Demo.notepad], jobs: [])).model
        model.sheet = .rename(Demo.notepad)
        let waiting = Task { try await model.untilNothingIsInUse() }
        try? await Task.sleep(for: .milliseconds(20))
        waiting.cancel()
        await #expect(throws: CancellationError.self) { try await waiting.value }
    }

    @Test func aNewerVersionIsOfferedUntilThereIsNone() async {
        let model = await Fixture(Library(engine: Demo.library().engine, programs: [Demo.notepad], jobs: [])).model
        var found = Demo.release
        let files = UpdateFiles(app: URL(filePath: "/nowhere/App.app"), bundleID: "\(Brand.bundleID).test")
        let updates = Updates(model: model, version: "1.1", files: files) { found }
        // The window waits for the end of a question, the button in the main window does not.
        model.sheet = .rename(Demo.notepad)
        updates.start()
        await eventually { updates.available == found }
        #expect(updates.stage == .offered(found) && !updates.wasShown)
        updates.dismissed()
        #expect(updates.available == found)
        await updates.end()

        found = Release(version: "1.1", notes: "", archive: found.archive, size: 1, sha256: "")
        updates.start()
        await eventually { updates.stage == .upToDate }
        #expect(updates.available == nil && !updates.wasShown)
        await updates.end()
    }

    @Test func aWindowOfItsOwnOpensOnlyWhenNothingIsInTheWay() async {
        let model = await Fixture(Library(engine: Demo.library().engine, programs: [Demo.notepad], jobs: [])).model
        #expect(model.isAtRest)
        model.sheet = .rename(Demo.notepad)
        #expect(!model.isAtRest)
        model.sheet = nil
        model.isSettingsOpen = true
        #expect(!model.isAtRest)
        let installing = await Fixture(Library(engine: Demo.library().engine, programs: [], jobs: [Demo.job("j", "Paint", .installing)])).model
        let settingUp = await Fixture(Library(engine: Demo.noEngine, programs: [], jobs: [])).model
        #expect(!installing.isAtRest && !settingUp.isAtRest)
    }

    @Test func versionsAreComparedByNumber() {
        for (newer, older) in [("0.1.1", "0.1.0"), ("0.10", "0.9.1"), ("1.0", "0.99.99"), ("1.0.0.1", "1")] {
            #expect(Version.isNewer(newer, than: older) && !Version.isNewer(older, than: newer))
        }
        #expect(!Version.isNewer("1.0", than: "1") && !Version.isNewer("1", than: "1.0"))
    }

    @Test func onlyACompleteAnswerFromGitHubNamesARelease() throws {
        let source = try #require(ReleaseSource(info: [
            "OCLatestRelease": "https://api.github.com/repos/a/b/releases/latest", "OCReleaseDownloads": "https://github.com/a/b/releases/download",
        ]))
        let sum = String(repeating: "0a", count: 32)
        func answer(tag: String = "v0.2.0", name: String = "OpenCross.zip", size: Int = 5, digest: String = #""sha256:\#(String(repeating: "0a", count: 32))""#) -> Data {
            Data(#"{"tag_name":"\#(tag)","body":"New","assets":[{"name":"\#(name)","size":\#(size),"digest":\#(digest),"browser_download_url":"https://example.com/x"}]}"#.utf8)
        }
        let release = try source.release(from: answer())
        #expect(release.version == "0.2.0" && release.notes == "New" && release.size == 5 && release.sha256 == sum)
        #expect(release.archive.absoluteString == "https://github.com/a/b/releases/download/v0.2.0/OpenCross.zip")
        let wrong = [
            answer(tag: "v0.2.0/../../x"), answer(tag: "0.2.0"), answer(tag: "nightly"), answer(name: "Other.zip"), answer(size: 0),
            answer(size: 1 << 40), answer(digest: "null"), answer(digest: #""md5:00""#), Data("<html>".utf8), Data(),
        ]
        for data in wrong { #expect(throws: UpdateFault.unclear) { try source.release(from: data) } }
        #expect(ReleaseSource(info: nil) == nil)
    }

    @Test func everyFaultHasWordsAndAWayOn() {
        let all: [UpdateFault] = [.notLooked, .notDownloaded, .unclear, .refused, .needsMacOS("28.0"), .notHere, .notAllowed, .notInstalled]
        for fault in all { #expect(!fault.title.isEmpty && !fault.detail.isEmpty) }
        #expect(UpdateFiles.fault(URLError(.cancelled), .notLooked) is CancellationError)
        #expect(UpdateFiles.fault(URLError(.timedOut), .notLooked) as? UpdateFault == .notLooked)
        #expect(UpdateFiles.fault(UpdateFault.refused, .notLooked) as? UpdateFault == .refused)
    }

    @Test func whatIsNewIsShownAsLines() {
        let lines = Notes.lines("## News\n\n- **Bold** and [a link](https://example.com)\nPlain")
        #expect(lines.map { String($0.words.characters) } == ["News", "Bold and a link", "Plain"] && lines.map(\.isItem) == [false, true, false])
    }

    @Test func whatIsBeingInstalledIsNamed() async {
        let jobs = [Demo.job("j", "Paint", .installing), Demo.job("f", "Broken", .failed)]
        let model = await Fixture(Library(engine: Demo.library().engine, programs: [Demo.notepad], jobs: jobs)).model
        #expect(model.inUse == ["“Paint”"])
        #expect(Strings.Update.waitsDetail(model.inUse).hasPrefix("In use now: “Paint”. "))
    }

    @Test func theUpdateGoesOnWhenTheLastProgramHasClosed() async {
        let model = await Fixture(Library(engine: Demo.library().engine, programs: [Demo.notepad], jobs: [])).model
        await model.open(Demo.notepad)
        #expect(model.inUse == ["“\(Demo.notepad.name)”"])
        var goesOn = false
        let waiting = Task {
            try? await model.untilNothingIsInUse()
            goesOn = true
        }
        try? await Task.sleep(for: .milliseconds(50))
        #expect(!goesOn)
        await model.stop(Demo.notepad)
        await waiting.value
        #expect(goesOn && model.inUse.isEmpty)
    }
}
