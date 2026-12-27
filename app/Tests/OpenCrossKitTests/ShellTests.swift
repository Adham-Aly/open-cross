import AppKit
import CoreBindings
import Foundation
import SwiftUI
import Testing

@testable import OpenCrossKit

private let noEngine = Library(engine: Demo.noEngine, programs: [], jobs: [])
private let paint = Demo.job("j", "Paint", .installing)
private let video = Demo.job("v", "Video Player", .downloading, fraction: 0.5)
private let setup = Demo.job("s", Brand.name, .downloading, kind: .setup, fraction: 0.41)

@MainActor @Suite struct Menus {
    private func enabled(_ model: AppModel, window: WindowKind? = .main) -> [ProgramCommand] {
        let state = MenuState(model: model, window: window)
        return ProgramCommand.allCases.filter(state.canRun)
    }

    @Test func nothingAppliesWithoutASelection() async {
        let model = await Fixture().model
        model.selection = nil
        #expect(enabled(model).isEmpty)
        #expect(MenuState(model: model, window: .main).canAdd)
        #expect(MenuState(model: model, window: .main).canToggleDetails)
        #expect(MenuState(model: model, window: .main).canOpenSettings)
    }

    @Test func commandsFollowTheSelectedProgram() async {
        let model = await Fixture().model
        model.selection = "notepad"
        #expect(enabled(model) == [.open, .openFile, .showFiles, .tryFix, .rename, .addTo, .advanced, .delete])
        await model.open(Demo.notepad)
        #expect(enabled(model).contains(.stop))
        #expect(!enabled(model).contains(.open))
        model.selection = Demo.steam.id
        #expect(!enabled(model).contains(.openFile))
        #expect(!enabled(model).contains(.addTo))
        #expect(enabled(model).contains(.hide))
    }

    @Test func aSelectedJobIsNotAProgram() async {
        let model = await Fixture(Demo.library(jobs: [paint])).model
        model.selection = paint.id
        #expect(enabled(model).isEmpty)
    }

    @Test func commandsNeedTheMainWindowInFront() async {
        let model = await Fixture().model
        model.selection = "notepad"
        #expect(enabled(model, window: nil).isEmpty)
        #expect(enabled(model, window: .text).isEmpty)
        #expect(!MenuState(model: model, window: nil).canToggleDetails)
        #expect(MenuState(model: model, window: nil).canAdd, "adding opens the window itself")
    }

    @Test func aQuestionComesFirst() async {
        let model = await Fixture().model
        model.selection = "notepad"
        model.sheet = .rename(Demo.notepad)
        #expect(enabled(model).isEmpty)
        #expect(!MenuState(model: model, window: .main).canAdd)
        #expect(!MenuState(model: model, window: .main).canToggleDetails)
        model.sheet = nil
        model.failure = Failure(message: Demo.downloadFailed, subject: .app, again: nil)
        #expect(enabled(model).isEmpty)
        model.failure = nil
        #expect(!enabled(model).isEmpty)
        await model.choose { _ in
            #expect(enabled(model).isEmpty)
            #expect(!MenuState(model: model, window: nil).canAdd, "a second panel would ask the same")
        }
        #expect(!enabled(model).isEmpty)
    }

    @Test func beforeSetupOnlyTheSettingsOpen() async {
        let model = await Fixture(noEngine).model
        let state = MenuState(model: model, window: .main)
        #expect(!state.canAdd && !state.canAddSteam && !state.canFind && !state.canToggleDetails)
        #expect(state.canOpenSettings)
        let moved = AppModel(core: RecordingCore(), desktop: DemoDesktop(), isTranslocated: true)
        await moved.start()
        #expect(!MenuState(model: moved, window: .main).canOpenSettings)
    }

    @Test func steamIsOfferedOnce() async {
        #expect(await !MenuState(model: Fixture().model, window: .main).canAddSteam)
        #expect(await MenuState(model: Fixture(Demo.library([])).model, window: .main).canAddSteam)
    }

    @Test func findNeedsSomethingToSearch() async {
        let few = await Fixture().model
        #expect(!MenuState(model: few, window: .main).canFind)
        #expect(MenuState(model: few, window: .text).canFind)
        let many = await Fixture(Demo.library(Demo.programs + [Demo.program("nine", "Ninth")])).model
        #expect(MenuState(model: many, window: .main).canFind)
        #expect(!MenuState(model: many, window: nil).canFind)
    }

    @Test func theFrontWindowIsFollowed() {
        let front = FrontWindow()
        func window(_ id: String) -> NSWindow {
            let window = NSWindow(contentRect: .zero, styleMask: .titled, backing: .buffered, defer: true)
            window.isReleasedWhenClosed = false
            window.identifier = NSUserInterfaceItemIdentifier(id)
            return window
        }
        func post(_ name: Notification.Name, _ window: NSWindow) { NotificationCenter.default.post(name: name, object: window) }
        let (main, text, help) = (window(WindowID.main), window(WindowID.acknowledgements), window(WindowID.help))
        #expect(front.kind == nil)
        post(NSWindow.didBecomeKeyNotification, main)
        #expect(front.kind == .main)
        post(NSWindow.didBecomeKeyNotification, text)
        post(NSWindow.didResignKeyNotification, main)
        #expect(front.kind == .text)
        post(NSWindow.didResignKeyNotification, text)
        #expect(front.kind == nil)
        post(NSWindow.didBecomeKeyNotification, main)
        post(NSWindow.didBecomeKeyNotification, help)
        #expect(front.kind == nil)
    }

    @Test func keysBelongToTheTextBeingEdited() throws {
        func key(_ characters: String, _ code: UInt16, _ flags: NSEvent.ModifierFlags) throws -> NSEvent {
            try #require(
                NSEvent.keyEvent(
                    with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0, windowNumber: 0, context: nil,
                    characters: characters, charactersIgnoringModifiers: characters, isARepeat: false, keyCode: code))
        }
        let editor = NSTextView(frame: NSRect(x: 0, y: 0, width: 200, height: 20))
        editor.string = "notepad"
        editor.setSelectedRange(NSRange(location: 4, length: 0))
        let delete = try key("\u{7F}", 51, .command)
        #expect(TextEditing.takesKey(delete, in: editor))
        #expect(editor.string == "pad")
        #expect(!TextEditing.takesKey(delete, in: nil))
        #expect(!TextEditing.takesKey(delete, in: NSView()))
        editor.isEditable = false
        #expect(!TextEditing.takesKey(delete, in: editor))
    }
}

@MainActor @Suite struct Quitting {
    /// Its `close` ends only when told to.
    private final class StuckApi: CoreApi, @unchecked Sendable {
        let release = DispatchSemaphore(value: 0)
        override func startup() throws {}
        override func library() throws -> Library { Demo.library() }
        override func close() throws { release.wait() }
    }

    /// A delegate whose question is answered by the test, and whose reply is only counted.
    @MainActor private final class Exit {
        let delegate = AppDelegate()
        var questions: [QuitQuestion] = []
        var hides = 0
        var replies = 0

        init(_ model: AppModel?, stops: Bool = true) {
            delegate.model = model
            delegate.ask = { [unowned self] in
                questions.append($0)
                return stops
            }
            delegate.hideWindows = { [unowned self] in hides += 1 }
            delegate.reply = { [unowned self] in replies += 1 }
        }

        func quit() -> NSApplication.TerminateReply { delegate.applicationShouldTerminate(.shared) }
    }

    @Test func wording() throws {
        #expect(QuitQuestion(stopping: []) == nil)
        #expect(try #require(QuitQuestion(stopping: [paint])).title == "Stop installing “Paint”?")
        #expect(try #require(QuitQuestion(stopping: [paint, video])).title == "Stop 2 installations?")
        let ofSetup = try #require(QuitQuestion(stopping: [setup]))
        #expect(ofSetup.title == "Stop setting up OpenCross?")
        #expect(ofSetup.keep == "Continue Setup")
    }

    @Test func keepingIsTheDefaultButton() throws {
        let alert = try #require(QuitQuestion(stopping: [paint])).makeAlert()
        #expect(alert.buttons.map(\.title) == ["Keep Installing", "Stop and Quit"])
        #expect(alert.buttons[0].keyEquivalent == "\r")
        #expect(alert.buttons[1].hasDestructiveAction)
    }

    @Test func escapeKeepsInstalling() throws {
        let alert = try #require(QuitQuestion(stopping: [paint])).makeAlert()
        let keeps = alert.buttons[0]
        let pressed = Pressed()
        (keeps.target, keeps.action) = (pressed, #selector(Pressed.press))
        let escape = try #require(
            NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: alert.window.windowNumber, context: nil,
                characters: "\u{1b}", charactersIgnoringModifiers: "\u{1b}", isARepeat: false, keyCode: 53))
        #expect(alert.window.performKeyEquivalent(with: escape))
        #expect(pressed.count == 1)
    }

    private final class Pressed: NSObject {
        var count = 0
        @objc func press() { count += 1 }
    }

    @Test func withoutJobsItEndsAtOnce() async {
        let fixture = await Fixture()
        let exit = Exit(fixture.model)
        #expect(exit.quit() == .terminateLater)
        await eventually { exit.replies == 1 }
        #expect(exit.questions.isEmpty)
        #expect(fixture.core.calls.last == "close")
    }

    @Test func keepInstallingChangesNothing() async {
        let fixture = await Fixture(Demo.library(jobs: [paint]))
        let exit = Exit(fixture.model, stops: false)
        #expect(exit.quit() == .terminateCancel)
        #expect(exit.quit() == .terminateCancel)
        #expect(exit.questions.count == 2)
        #expect(exit.hides == 0)
        #expect(!fixture.core.calls.contains("close"))
    }

    @Test func stopAndQuitClosesTheCoreOnce() async {
        let fixture = await Fixture(Demo.library(jobs: [paint]))
        let exit = Exit(fixture.model)
        #expect(exit.quit() == .terminateLater)
        #expect(exit.quit() == .terminateCancel, "the first Quit still waits")
        await eventually { exit.replies == 1 }
        #expect(exit.questions.count == 1)
        #expect(exit.hides == 1)
        #expect(fixture.core.calls.filter { $0 == "close" }.count == 1)
    }

    @Test func aCoreThatHangsDoesNotKeepTheAppOpen() async {
        let api = StuckApi(noHandle: CoreApi.NoHandle())
        let model = AppModel(core: LiveCore(connect: { _ in api }), desktop: DemoDesktop())
        await model.start()
        let exit = Exit(model)
        exit.delegate.patience = .milliseconds(20)
        #expect(exit.quit() == .terminateLater)
        await eventually { exit.replies == 1 }
        api.release.signal()
    }
}

@MainActor @Suite struct OpeningFiles {
    @Test func filesWaitForTheStart() async {
        let model = AppModel(core: RecordingCore(), desktop: DemoDesktop())
        let delegate = AppDelegate()
        delegate.model = model
        var shown = 0
        delegate.openMainWindow = { shown += 1 }
        delegate.application(.shared, open: [URL(filePath: "/d/Paint Setup.exe"), URL(string: "https://example.com/a.exe")!])
        #expect(shown == 1)
        #expect(model.waitingFiles.map(\.path) == ["/d/Paint Setup.exe"])
        await model.start()
        await eventually { if case .add? = model.sheet { true } else { false } }
    }

    @Test func theDockIconOpensTheWindowOnlyWhenNoneIsThere() {
        let delegate = AppDelegate()
        var shown = 0
        delegate.openMainWindow = { shown += 1 }
        #expect(delegate.applicationShouldHandleReopen(.shared, hasVisibleWindows: true))
        #expect(shown == 0)
        #expect(!delegate.applicationShouldHandleReopen(.shared, hasVisibleWindows: false))
        #expect(shown == 1)
        #expect(!delegate.applicationShouldTerminateAfterLastWindowClosed(.shared))
    }
}

@MainActor @Suite struct TheDockIcon {
    @Test func showsWhatIsKnown() async {
        #expect(await DockProgress.State(Fixture().model) == .none)
        #expect(await DockProgress.State(Fixture(Demo.library(jobs: [paint])).model) == .unknown)
        #expect(await DockProgress.State(Fixture(Demo.library(jobs: [video])).model) == .percent(50))
        let fixture = await Fixture(Library(engine: Demo.noEngine, programs: [], jobs: [setup]))
        #expect(DockProgress.State(fixture.model) == .percent(24), "the download is a part of the whole way")
        let failed = Demo.job("f", "Paint", .failed, message: Demo.installerFailed("Paint"))
        #expect(await DockProgress.State(Fixture(Demo.library(jobs: [failed])).model) == .none)
    }

    /// How much of the bar's middle line is white.
    private func filled(_ state: DockProgress.State) throws -> Double {
        let view = DockTileView(icon: NSImage(size: NSSize(width: 128, height: 128)), state: state)
        let bitmap = try #require(view.bitmapImageRepForCachingDisplay(in: view.bounds))
        view.cacheDisplay(in: view.bounds, to: bitmap)
        let scale = bitmap.pixelsWide / 128
        let line = (24..<104).map { bitmap.colorAt(x: $0 * scale, y: (128 - 25) * scale) }
        return Double(line.filter { ($0?.whiteComponentOfGray ?? 0) > 0.9 }.count) / Double(line.count)
    }

    @Test func theBarGrows() throws {
        #expect(try filled(.percent(0)) == 0)
        #expect(try (0.4...0.6).contains(filled(.percent(50))))
        #expect(try filled(.percent(100)) > 0.95)
        #expect(try (0.3...0.7).contains(filled(.unknown)))
    }
}

@MainActor @Suite struct ProgressOfTheSetup {
    @Test func theBarFollowsTheDownloadAfterTheWait() async throws {
        let fixture = await Fixture(noEngine)
        let host = NSHostingView(rootView: RootView().environment(fixture.model).background(.white))
        let window = OffscreenWindow(host, size: CGSize(width: 860, height: 600))
        // One after another, as on the screen: at first nothing is known.
        for fraction in [nil, 0.1, 0.3, 0.5, 0.7, 0.8] {
            var job = setup
            job.fraction = fraction
            await fixture.core.demo.publish(job)
            for _ in 0..<15 {
                window.layoutIfNeeded()
                try await Task.sleep(for: .milliseconds(20))
            }
        }
        // The bar moves there. The download is a part of the whole way.
        await eventually {
            window.layoutIfNeeded()
            window.displayIfNeeded()
            return (try? filled(in: host)).map((0.4...0.58).contains) ?? false
        }
    }

    /// How much of the bar is darker than its ground.
    private func filled(in view: NSView) throws -> Double {
        func find(in view: NSView) -> NSProgressIndicator? { view as? NSProgressIndicator ?? view.subviews.lazy.compactMap(find).first }
        let bar = try #require(find(in: view))
        let bitmap = try #require(bar.bitmapImageRepForCachingDisplay(in: bar.bounds))
        bar.cacheDisplay(in: bar.bounds, to: bitmap)
        let line = (0..<bitmap.pixelsWide).map { bitmap.colorAt(x: $0, y: bitmap.pixelsHigh / 2)?.usingColorSpace(.deviceRGB) }
        return Double(line.count { $0.map { $0.alphaComponent > 0.5 && $0.redComponent < 0.75 } ?? false }) / Double(line.count)
    }
}

@Suite struct ShellWords {
    @Test func theCoreNamesThePartsOfThePreparation() {
        #expect(Strings.Shell.step(of: setup) == "Downloading…")
        let known = Demo.job("s", "", .downloading, kind: .setup, detail: "223 of 295 MB")
        #expect(Strings.Shell.step(of: known) == "Downloading 223 of 295 MB", "beside it stands how far everything is")
        #expect(Strings.Shell.step(of: Demo.job("s", "", .preparing, kind: .setup, detail: "Unpacking")) == "Unpacking…")
        #expect(Strings.Shell.step(of: Demo.job("s", "", .preparing, kind: .setup)) == "Preparing…")
    }
}

extension NSColor {
    fileprivate var whiteComponentOfGray: CGFloat {
        guard let rgb = usingColorSpace(.deviceRGB), rgb.alphaComponent > 0.9 else { return 0 }
        return min(rgb.redComponent, rgb.greenComponent, rgb.blueComponent)
    }
}
