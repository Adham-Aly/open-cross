import AppKit
import CoreBindings
import SwiftUI
import Testing

@testable import OpenCrossKit

/// The buttons of alerts as AppKit gets them, in a window that is never on the screen.
@MainActor @Suite struct AlertButtons {
    /// The titles of the buttons that Return and Escape press.
    private func keys(_ library: Library = Demo.library(), _ change: (AppModel) -> Void) async throws -> [String: String] {
        let model = await Fixture(library).model
        let view = Color.clear.failureAlert(isPresenting: true).environment(model)
        let window = OffscreenWindow(NSHostingView(rootView: view), size: CGSize(width: 400, height: 300))
        window.layoutIfNeeded()
        change(model)
        await eventually("no alert") {
            window.layoutIfNeeded()
            return window.ourSheet != nil
        }
        func buttons(in view: NSView) -> [NSButton] { (view as? NSButton).map { [$0] } ?? view.subviews.flatMap(buttons) }
        let content = try #require(window.ourSheet?.contentView)
        return Dictionary(buttons(in: content).filter { !$0.keyEquivalent.isEmpty }.map { ($0.keyEquivalent, $0.title) }) { a, _ in a }
    }

    private func failure(_ actions: [UiAction]) -> Failure {
        Failure(message: Demo.message("code", "Title", "", actions), subject: .program("notepad"), again: {})
    }

    @Test func whatWasOnlyReadIsClosedWithReturn() async throws {
        #expect(try await keys { $0.failure = failure([.dismiss]) } == ["\r": "OK"])
    }

    @Test func returnTakesTheSuggestionAndEscapeNothing() async throws {
        #expect(try await keys { $0.failure = failure([.retry, .dismiss]) } == ["\r": "Try Again", "\u{1b}": "Dismiss"])
    }

    @Test func noKeyLosesWork() async throws {
        #expect(try await keys { $0.failure = failure([.stopAndContinue, .dismiss]) } == ["\u{1b}": "Dismiss"])
        var open = Demo.notepad
        open.state = .running
        open.restartNeeded = true
        #expect(try await keys(Demo.library([open])) { $0.askToRestart(open) } == ["\u{1b}": "Later"])
    }

    /// An alert shows three buttons and drops the others without a word, the one that closes it among them.
    @Test func moreAnswersThanAnAlertHoldsGetASheetWithAllOfThem() async throws {
        let actions: [UiAction] = [.showInstaller, .retry, .copyReport, .showLog, .dismiss]
        let fixture = await Fixture()
        var message = Demo.message("installer-failed", "“vcredist.exe” was not installed", "It ended with error 5.", actions)
        message.logPath = "/logs/w"
        var job = Demo.job("w", "vcredist.exe", .failed, kind: .addition, message: message)
        (job.program, job.work) = ("notepad", .adding)
        await fixture.core.demo.publish(job)
        let interface = Interface(fixture.model)
        try await interface.waitFor("the sheet") { interface.isShowingSheet }
        for action in actions { try await interface.control(Strings.title(of: action)) }

        try await interface.press(Strings.title(of: .showLog))
        await eventually { !fixture.desktop.actions.isEmpty }
        #expect(fixture.model.failure != nil && interface.isShowingSheet, "the question is still open beside the log")
        try await interface.press(Strings.title(of: .dismiss))
        try await interface.waitFor("the end of the sheet") { !interface.isShowingSheet }
        #expect(fixture.model.failure == nil)
        #expect(fixture.core.calls.last == "dismissJob w")
    }
}
