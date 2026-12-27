import AppKit
import SwiftUI
import Testing

@testable import OpenCrossKit

/// The main window with its sheets and alerts, off the screen, used by what each control offers to VoiceOver.
@MainActor final class Interface {
    private let window: OffscreenWindow
    /// Kept, because what was dropped is read later.
    private var drags: [FileDrag] = []

    /// `isHeard`: as with VoiceOver on, which the controls can only be found with and which costs time.
    init(_ model: AppModel, size: CGSize = CGSize(width: 900, height: 700), isHeard: Bool = true) {
        if isHeard { AccessibilityTree.prepare() }
        let host = NSHostingView(rootView: RootView().environment(model))
        host.sceneBridgingOptions = [.title, .toolbars]
        window = OffscreenWindow(host, size: size)
    }

    /// The sheet or alert in front, else the window.
    private var front: NSWindow { window.ourSheet ?? window }

    var isShowingSheet: Bool { front !== window }

    private func draw() {
        for shown in [window, front] {
            shown.layoutIfNeeded()
            shown.displayIfNeeded()
        }
    }

    /// What the screen does 60 times a second.
    func nextFrame() async throws {
        draw()
        try await Task.sleep(for: .milliseconds(16))
    }

    /// The cards, by so many points.
    func scroll(by distance: CGFloat) throws {
        func find(in view: NSView) -> NSScrollView? { view as? NSScrollView ?? view.subviews.lazy.compactMap(find).first }
        let clip = try #require(window.contentView.flatMap(find)).contentView
        clip.scroll(to: clip.constrainBoundsRect(clip.bounds.offsetBy(dx: 0, dy: distance)).origin)
        clip.enclosingScrollView?.reflectScrolledClipView(clip)
    }

    func elements() -> [AccessibilityTree.Element] {
        draw()
        return AccessibilityTree(front).elements
    }
    var words: String { elements().map { "\($0.role.rawValue) “\($0.words)”\($0.isEnabled ? "" : " (off)")" }.joined(separator: "\n") }

    private static let onlyRead: Set<NSAccessibility.Role> = [.staticText, NSAccessibility.Role(rawValue: "AXHeading")]

    /// Waits for a control with these words that can be used, and that says this about its state and its use.
    @discardableResult
    func control(
        _ words: String, state: String? = nil, hint: String? = nil, sourceLocation: SourceLocation = #_sourceLocation
    ) async throws -> AccessibilityTree.Element {
        func isWanted(_ element: AccessibilityTree.Element) -> Bool {
            element.words == words && element.isEnabled && !Self.onlyRead.contains(element.role)
                && state.map { (AccessibilityTree.text("accessibilityValue", of: element.object) ?? "").contains($0) } ?? true
                && hint.map { AccessibilityTree.text("accessibilityHelp", of: element.object) == $0 } ?? true
        }
        let end = ContinuousClock.now + generousTime
        while ContinuousClock.now < end {
            if let found = elements().first(where: isWanted) { return found }
            try await Task.sleep(for: .milliseconds(20))
        }
        Issue.record("no “\(words)” \(state ?? "") in\n\(self.words)", sourceLocation: sourceLocation)
        throw TestingError(description: "a control is missing")
    }

    /// On the screen, which is far from it.
    func frame(of words: String, sourceLocation: SourceLocation = #_sourceLocation) async throws -> CGRect {
        let element = try await control(words, sourceLocation: sourceLocation)
        return try #require(element.object.accessibilityFrame?(), sourceLocation: sourceLocation)
    }

    func press(_ words: String, hint: String? = nil, sourceLocation: SourceLocation = #_sourceLocation) async throws {
        let element = try await control(words, hint: hint, sourceLocation: sourceLocation)
        if let alert = window.ourSheet, let button = (element.object as? NSButtonCell)?.controlView as? NSButton {
            // An alert. Its own way to end stops the run loop, which ends a test process, and with success.
            return window.endSheet(alert, returnCode: NSApplication.ModalResponse(button.tag))
        }
        #expect(element.object.accessibilityPerformPress?() == true, "“\(words)” cannot be pressed", sourceLocation: sourceLocation)
    }

    /// One of the further actions of a control.
    func perform(_ action: String, on words: String, sourceLocation: SourceLocation = #_sourceLocation) async throws {
        let element = try await control(words, sourceLocation: sourceLocation)
        let actions = (element.object.accessibilityCustomActions?() ?? nil) ?? []
        let found = try #require(actions.first { $0.name == action }, "\(actions.map(\.name))", sourceLocation: sourceLocation)
        if let handler = found.handler {
            #expect(handler(), sourceLocation: sourceLocation)
        } else {
            _ = (found.target as AnyObject?)?.perform(found.selector, with: found)
        }
    }

    /// Drops a file as from Finder, on the control with these words or else on the middle of the window.
    func drop(_ file: String, on words: String? = nil, sourceLocation: SourceLocation = #_sourceLocation) async throws {
        draw()
        var place = CGPoint(x: window.frame.width / 2, y: window.frame.height / 2)
        if let words {
            let element = try await control(words, sourceLocation: sourceLocation)
            let frame = window.convertFromScreen(try #require(element.object.accessibilityFrame?(), sourceLocation: sourceLocation))
            place = CGPoint(x: frame.midX, y: window.frame.height - frame.midY)
        }
        let drag = FileDrag(file, over: window)
        drags.append(drag)
        try drag.move(to: place, sourceLocation: sourceLocation)
        try await Task.sleep(for: .milliseconds(50))
        drag.drop(sourceLocation: sourceLocation)
    }

    /// On the middle of the sheet that is open.
    func dropOnSheet(_ file: String, sourceLocation: SourceLocation = #_sourceLocation) async throws {
        let sheet = try #require(window.ourSheet, sourceLocation: sourceLocation)
        let drag = FileDrag(file, over: sheet)
        drags.append(drag)
        try drag.move(to: CGPoint(x: sheet.frame.width / 2, y: sheet.frame.height / 2), sourceLocation: sourceLocation)
        try await Task.sleep(for: .milliseconds(50))
        drag.drop(sourceLocation: sourceLocation)
    }

    func waitFor(_ what: Comment, sourceLocation: SourceLocation = #_sourceLocation, _ condition: () -> Bool) async throws {
        let end = ContinuousClock.now + generousTime
        while !condition() {
            guard ContinuousClock.now < end else {
                Issue.record("\(what) did not come:\n\(words)", sourceLocation: sourceLocation)
                throw TestingError(description: "out of time")
            }
            draw()
            try await Task.sleep(for: .milliseconds(20))
        }
    }
}
