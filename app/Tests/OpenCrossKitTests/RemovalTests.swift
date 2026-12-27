import AppKit
import CoreBindings
import SwiftUI
import Testing

@testable import OpenCrossKit

@MainActor @Suite struct RemovingEverything {
    @Test func asksFirst() async {
        var running = Demo.notepad
        running.state = .running
        let fixture = await Fixture(Demo.library([running]))
        await fixture.model.askToRemoveEverything()
        guard case .ready(let view, hasChanged: false)? = fixture.model.removal else { return #expect(Bool(false)) }
        #expect(view.running == ["Notepad++"])
        #expect(!fixture.model.isLeaving)
        #expect(fixture.model.screen == .library, "nothing has happened yet")
        #expect(!MenuState(model: fixture.model, window: .main).canAdd)
        fixture.model.removal = nil
        #expect(fixture.core.calls == ["startup", "removal"])
    }

    @Test func closingTheQuestionWhileItIsMeasuredStaysClosed() async {
        let fixture = await Fixture(pace: .milliseconds(20))
        async let asked: Void = fixture.model.askToRemoveEverything()
        await eventually { fixture.model.removal == .measuring }
        fixture.model.removal = nil
        await asked
        #expect(fixture.model.removal == nil)
    }

    @Test func endsWithTheApp() async {
        let fixture = await Fixture()
        await fixture.model.askToRemoveEverything()
        guard case .ready(let view, _)? = fixture.model.removal else { return #expect(Bool(false)) }
        await fixture.model.removeEverything(filesToo: true)
        #expect(fixture.core.calls.last == "removeEverything true \(view.goes.count + view.withFiles.count)", "with all that was shown")
        #expect(fixture.model.removal == .done(staying: []))
        #expect(fixture.model.screen == .leaving)
        #expect(!fixture.model.canAdd)
        #expect(fixture.desktop.actions == [.announce("OpenCross’s data was deleted")])
        // The library is empty by now, but the welcome page must not come back.
        fixture.core.send(.libraryChanged)
        for _ in 0..<20 { await Task.yield() }
        #expect(fixture.model.library == Demo.library())
        #expect(fixture.model.screen == .leaving)
    }

    @Test func whatIsLeftCanBeTriedAgain() async {
        let fixture = await Fixture()
        fixture.core.refuse("removeEverything", "not-removed", actions: [.retry])
        await fixture.model.removeEverything(filesToo: true)
        guard case .unfinished(let message, filesToo: true)? = fixture.model.removal else { return #expect(Bool(false)) }
        #expect(message.code == "not-removed")
        #expect(fixture.model.isLeaving)
        #expect(fixture.model.failure == nil)
        await fixture.model.removeEverything(filesToo: false)
        #expect(fixture.core.calls.suffix(2) == ["removeEverything true 0", "removeEverything false 0"])
        #expect(fixture.model.removal == .done(staying: [], someWereDeleted: true))
    }

    /// Something was added while the list was open.
    @Test func whatHasChangedIsShownBeforeItGoes() async throws {
        let fixture = await Fixture()
        await fixture.model.askToRemoveEverything()
        fixture.core.refuse("removeEverything", "removal-changed")
        await fixture.model.removeEverything(filesToo: false)
        guard case .ready(var view, hasChanged: true)? = fixture.model.removal else { return #expect(Bool(false)) }
        #expect(!fixture.model.isLeaving && fixture.model.failure == nil)
        #expect(fixture.desktop.actions == [.announce(Strings.Removal.changed)])
        #expect(try await words(.ready(view, hasChanged: true), "Delete Data").contains(Strings.Removal.changed))
        #expect(!view.withFiles.isEmpty)
        // One that is damaged. What it has saved is copied out of the data.
        let data = try #require(view.goes.first { $0.kind == .engine }?.path)
        view.withFiles.append(item(.files, ["Paint"], path: data + "/bottles/paint", count: 1, bytes: 1000))
        fixture.model.removal = .ready(view)
        await fixture.model.removeEverything(filesToo: false)
        view.withFiles[view.withFiles.count - 1].path = nil
        #expect(fixture.model.removal == .done(staying: view.withFiles), "the end names what was kept")
    }

    @Test func theEndDoesNotSayThatHalfDeletedFilesStay() async throws {
        let fixture = await Fixture()
        await fixture.model.askToRemoveEverything()
        fixture.core.refuse("removeEverything", "not-removed", actions: [.retry])
        await fixture.model.removeEverything(filesToo: true)
        fixture.core.refuse("removeEverything", "not-removed", actions: [.retry])
        await fixture.model.removeEverything(filesToo: false)
        await fixture.model.removeEverything(filesToo: false)
        #expect(fixture.model.removal == .done(staying: [], someWereDeleted: true))
        #expect(try await words(.done(staying: [], someWereDeleted: true), "Quit").contains(Strings.Removal.someWereDeleted))
    }

    @Test(arguments: ["did-not-stop", "settings-not-saved", "saves-not-copied"]) func aRefusalChangesNothing(code: String) async throws {
        let fixture = await Fixture()
        fixture.core.refuse("removeEverything", code, actions: [.retry, .dismiss])
        var others: [String] = []
        fixture.model.beforeRemoval = { others.append("ended \(fixture.core.calls.count) \(fixture.model.isLeaving)") }
        fixture.model.afterRefusedRemoval = { others.append("goes on \(fixture.model.isLeaving)") }
        await fixture.model.removeEverything(filesToo: false)
        #expect(fixture.model.removal == nil)
        #expect(fixture.model.screen == .library)
        #expect(fixture.model.canAdd)
        #expect(others == ["ended 1 true", "goes on false"], "before the core is asked")
        let failure = try #require(fixture.model.failure)
        #expect(failure.subject == .settings)
        await fixture.model.answer(failure, with: .retry)
        #expect(fixture.model.removal == .done(staying: []))
    }

    @Test(arguments: [true, false]) func quittingForgetsThePreferencesOnlyWhenAllIsGone(removes: Bool) async {
        let job = Demo.job("j", "Paint", .installing)
        let fixture = await Fixture(Demo.library(jobs: removes ? [job] : []))
        let delegate = AppDelegate()
        delegate.model = fixture.model
        var questions = 0, replies = 0
        delegate.ask = { _ in
            questions += 1
            return true
        }
        delegate.hideWindows = {}
        delegate.reply = {
            #expect(fixture.desktop.actions.contains(.forgetPreferences) == removes, "before the end")
            replies += 1
        }
        if removes { await fixture.model.removeEverything(filesToo: false) }
        #expect(delegate.applicationShouldTerminate(.shared) == .terminateLater)
        await eventually { replies == 1 }
        #expect(questions == 0, "there is nothing left to stop")
    }

    /// AppKit does not even ask the app to quit while a sheet is open that forbids it, as each does by itself.
    @Test func theAppCanQuitFromTheLastPageOnly() async throws {
        let fixture = await Fixture()
        let settings = OffscreenWindow(NSHostingView(rootView: SettingsPane().environment(fixture.model)), size: CGSize(width: 540, height: 700))
        let unfinished = AppModel.Removal.unfinished(Demo.message("not-removed", "x", "y", [.retry]), filesToo: true)
        for (removal, canQuit) in [(AppModel.Removal.removing, false), (unfinished, true), (.removing, false), (.done(staying: []), true)] {
            fixture.model.removal = removal
            await eventually("\(removal)") {
                settings.layoutIfNeeded()
                return settings.ourSheet?.preventsApplicationTerminationWhenModal == !canQuit
            }
        }
    }

    // MARK: The sheet

    /// All of them, once the `expected` ones are there.
    private func words(_ removal: AppModel.Removal, _ expected: String...) async throws -> [String] {
        AccessibilityTree.prepare()
        let fixture = await Fixture()
        let window = OffscreenWindow(
            NSHostingView(rootView: RemovalSheet(removal: removal).environment(fixture.model)), size: CGSize(width: 460, height: 500))
        var words: [String] = []
        await eventually {
            window.layoutIfNeeded()
            words = AccessibilityTree(window).elements.map(\.words)
            return expected.allSatisfy(words.contains)
        }
        return words
    }

    @Test func theQuestionNamesWhatGoesAndWhatStays() async throws {
        var view = Demo.removal(of: Demo.handful)
        view.goes.append(item(.olderSaves, count: 2, bytes: 1_000_000))
        view.stays = [item(.unknown, ["notes.txt"], path: "/Users/you/OpenCross/notes.txt")]
        view.running = ["Paint"]
        let asked = try await words(.ready(view), "This is deleted", "This stays", "This stays in any case", "Delete Data")
        for text in [
            "This cannot be undone.", "This is deleted", "5 programs, \(Format.bytes(view.goes[0..<5].reduce(0) { $0 + $1.bytes! }))",
            "Older copies of saves, 1\u{A0}MB", "The present saves stay.", "This stays", "This stays in any case",
            "“Paint” is open and will be closed first. Unsaved work in it will be lost.", "Delete Data", "Cancel",
        ] {
            #expect(asked.contains(text), "\(text) in \(asked)")
        }
        #expect(asked.contains { $0.hasPrefix("Documents and saves") } && !asked.contains(Strings.Removal.changed))
        view.running = []
        #expect(try await !words(.ready(view), "Delete Data").contains { $0.contains("is open") })
    }

    private func item(_ kind: RemovalKind, _ names: [String] = [], path: String? = nil, count: UInt32 = 0, bytes: UInt64? = nil) -> RemovalItem {
        RemovalItem(kind: kind, names: names, path: path, count: count, bytes: bytes, withOlderSaves: false)
    }

    /// One whose data nobody can read has no name, and its saves go where nothing is yet.
    @Test func aDamagedProgramIsCountedAndItsSavesHaveAPlace() async throws {
        let programs = RemovalGroup.all([item(.program, ["A"], count: 1), item(.program, path: "/s/bottles/1")])
        #expect(programs.map(\.count) == [2] && programs[0].details.count == 2)
        let goes = [item(.engine, path: "/s"), item(.program, path: "/s/bottles/1")]
        let files = [item(.files, path: "/s/bottles/1"), item(.files, ["B"], path: "/sun/B")]
        #expect(files.outOfTheData(of: goes).map(\.path) == [nil, "/sun/B"])
        #expect(files.outOfTheData(of: []) == files)
    }

    /// With the tick they are deleted all the same, so they stay in the list.
    @Test func whatIsNotKeptIsNamedInEitherCase() {
        #expect(Strings.Removal.title(of: .notKept, 1) == "1 other file of programs")
        #expect(Strings.Removal.detail(of: .notKept, keepsFiles: true) != nil && Strings.Removal.detail(of: .notKept, keepsFiles: false) == nil)
    }

    @Test func aKindIsOneLineWithItsSize() {
        let groups = RemovalGroup.all([
            item(.program, ["A"], count: 1, bytes: 1000), item(.program, ["B", "C"], count: 2, bytes: 5000),
            item(.launchers, path: "/a", count: 3), item(.movedLauncher, ["A"], path: "/b/A.app", count: 1),
            item(.files, ["A"], path: "/f", count: 1, bytes: nil), item(.files, ["B"], path: "/g", count: 1, bytes: 2000),
        ])
        #expect(groups.map(\.kind) == [.program, .launchers, .files])
        #expect(groups.map(\.count) == [3, 4, 2] && groups.map(\.size) == ["6\u{A0}KB", nil, "2\u{A0}KB or more"])
        #expect(groups[0].details.map(\.names) == [["B", "C"], ["A"]], "the largest first")
        #expect(Strings.Removal.title(of: .launchers, 4) == "4 Mac apps for programs")
    }

    @Test func theEndNamesWhatStays() async throws {
        let done = try await words(.done(staying: [item(.sharedCaches, bytes: 1000)]), "Another app may use them as well.", "Quit")
        #expect(done.contains("You can now move OpenCross to the Trash.") && done.contains(Strings.Removal.permissions))
        #expect(done.contains("Another app may use them as well."))
        #expect(done.last == "Quit")
        let message = Demo.message("not-removed", "Not everything was removed", "Still there.", [.retry])
        #expect(try await words(.unfinished(message, filesToo: true), "Quit").suffix(3) == ["Keep the Documents", "Try Again", "Quit"])
        #expect(try await words(.unfinished(message, filesToo: false), "Quit").suffix(2) == ["Try Again", "Quit"])
        #expect(try await !words(.removing, Strings.Removal.removing).contains("Cancel"))
        #expect(try await words(.measuring, "Cancel").contains(Strings.Removal.title))
    }
}
