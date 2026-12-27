import AppKit
import CoreBindings
import SwiftUI
import Testing

@testable import OpenCrossKit

/// Return and Escape in the sheets, pressed in a window that is never on the screen.
@MainActor @Suite struct AddKeys {
    private final class KeyWindow: NSWindow {
        override var isKeyWindow: Bool { true }
    }

    private enum Key {
        case enter, escape, down
        var characters: String { self == .enter ? "\r" : self == .down ? "\u{F701}" : "\u{1B}" }
        var code: UInt16 { self == .enter ? 36 : self == .down ? 125 : 53 }
        var modifiers: NSEvent.ModifierFlags { self == .down ? [.numericPad, .function] : [] }
    }

    /// Some need others before them.
    private func press(_ key: Key, after others: [Key] = [], in sheet: AppModel.Sheet, of fixture: Fixture) async throws {
        fixture.model.sheet = sheet
        AccessibilityTree.prepare()
        let window = KeyWindow(contentRect: .zero, styleMask: .borderless, backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let host = NSHostingView(rootView: SheetContent(sheet: sheet).environment(fixture.model))
        window.contentView = host
        window.setContentSize(host.fittingSize)
        for key in others + [key] {
            let event = try #require(
                NSEvent.keyEvent(
                    with: .keyDown, location: .zero, modifierFlags: key.modifiers, timestamp: 0, windowNumber: window.windowNumber, context: nil,
                    characters: key.characters, charactersIgnoringModifiers: key.characters, isARepeat: false, keyCode: key.code))
            if key == .down {
                // It goes to the list or the search field, once that has the keyboard.
                await eventually("nothing takes the arrow keys") {
                    window.layoutIfNeeded()
                    return window.firstResponder !== window
                }
                let before = selected(in: window)
                window.sendEvent(event)
                await eventually("the arrow key selects nothing") {
                    window.layoutIfNeeded()
                    return selected(in: window) != before
                }
            } else if key == .enter, !others.isEmpty {
                // Not a shortcut of a button: the list answers with what the arrow keys have selected.
                window.sendEvent(event)
            } else {
                // The buttons take their shortcuts some turns of the run loop after the view was made. One that is off never does.
                await eventually("no button takes \(key)") {
                    window.layoutIfNeeded()
                    return window.performKeyEquivalent(with: event) || fixture.model.sheet != sheet
                }
            }
            window.layoutIfNeeded()
            try await Task.sleep(for: .milliseconds(20))
        }
        // Another can be there already, as the answer.
        await eventually { fixture.model.sheet != sheet }
    }

    /// The file that the arrow keys have reached.
    private func selected(in window: NSWindow) -> String? {
        AccessibilityTree(window).elements.first { $0.object.isAccessibilitySelected?() == true }?.words
    }

    /// What the button started goes on after the sheet is gone.
    private func check(
        _ key: Key, after others: [Key] = [], in sheet: AppModel.Sheet, library: Library = Demo.library(), calls wanted: [String],
        sourceLocation: SourceLocation = #_sourceLocation
    ) async throws {
        let fixture = await Fixture(library)
        let before = fixture.core.calls.count
        try await press(key, after: others, in: sheet, of: fixture)
        await eventually(sourceLocation: sourceLocation) { fixture.core.calls.count - before >= wanted.count }
        try await Task.sleep(for: .milliseconds(20))
        #expect(Array(fixture.core.calls[before...]) == wanted, sourceLocation: sourceLocation)
    }

    @Test func returnInstallsAndEscapeDoesNot() async throws {
        var offer = Demo.offer("Notepad++", .install)
        offer.bottles = [BottleChoice(id: "b", name: "Notepad++")]
        offer.suggestedBottle = "b"
        try await check(.enter, in: .add(offer), calls: ["install \(offer.path) b false"])
        try await check(.escape, in: .add(offer), calls: [])
        offer.bottles.append(BottleChoice(id: "game", name: "Game"))
        offer.suggestedBottle = nil
        offer.silent = false
        try await check(.enter, in: .add(offer), calls: ["install \(offer.path) nil true"])
    }

    @Test func aGameThatNeedsSteamGoesThereFirst() async throws {
        var offer = Demo.offer("Low Orbit", .open)
        let withoutSteam = Demo.library([Demo.notepad])
        offer.steam = Demo.needsSteam(.add)
        try await check(.enter, in: .add(offer), library: withoutSteam, calls: ["addSteam nil"])
        try await check(.escape, in: .add(offer), calls: [])
        offer.steam = Demo.needsSteam(.install(app: 440))
        try await check(.enter, in: .add(offer), calls: ["openSteam 440"])
        offer.steam = Demo.needsSteam(.open(program: "game"))
        try await check(.enter, in: .add(offer), calls: ["openProgram game"])
    }

    @Test func whatCannotWorkIsNotStartedByAKey() async throws {
        var offer = Demo.offer("Arena", .install)
        offer.blocked = true
        try await check(.enter, in: .add(offer), calls: [])
        try await check(.escape, in: .add(offer), calls: [])
    }

    @Test func checkingAndUnreadableFilesCanBeClosed() async throws {
        try await check(.escape, in: .checking(file: "/d/a.iso"), calls: [])
        try await check(.escape, in: .unreadable(file: "/d/a.jpg", Demo.notAWindowsFile), calls: [])
        try await check(.escape, in: .unreadable(file: "/d/a.zip", Demo.diskFull), calls: [])
    }

    @Test func theResultOfCheckingIsSpoken() async throws {
        let fixture = await Fixture()
        struct Follower: View {
            let model: AppModel
            var body: some View { if let sheet = model.sheet { SheetContent(sheet: sheet).environment(model) } }
        }
        fixture.model.sheet = .checking(file: "/d/a.iso")
        let window = OffscreenWindow(NSHostingView(rootView: Follower(model: fixture.model)), size: CGSize(width: 420, height: 300))
        window.layoutIfNeeded()
        fixture.model.sheet = .add(Demo.offer("Paint", .install))
        await eventually {
            window.layoutIfNeeded()
            return fixture.desktop.actions.contains(.announce("Install “Paint”?"))
        }
    }

    @Test func returnChoosesAnotherFile() async throws {
        let fixture = await Fixture()
        try await press(.enter, in: .unreadable(file: "/d/a.jpg", Demo.notAWindowsFile), of: fixture)
        await eventually { fixture.core.calls.last == "inspect /Users/you/Downloads/Paint Setup.exe" }
    }

    @Test func tryingAgainReadsTheFileAgain() async throws {
        let fixture = await Fixture()
        try await press(.enter, in: .unreadable(file: "/d/a.zip", Demo.diskFull), of: fixture)
        await eventually { if case .add? = fixture.model.sheet { true } else { false } }
        #expect(fixture.core.calls.last == "inspect /d/a.zip")
    }

    @Test func arrowsAndReturnTakeAProgramAndEscapeEndsTheJob() async throws {
        var job = Demo.job("j", "Game", .preparing)
        job.choices = Demo.choices
        for down in 1...2 {
            try await check(
                .enter, after: Array(repeating: .down, count: down), in: .choose(job), library: Demo.library(jobs: [job]),
                calls: ["choosePrograms j \(Demo.choices[down - 1].path)"])
        }
        // With a search field the same keys work.
        job.choices = Demo.manyFiles
        try await check(
            .enter, after: [.down], in: .choose(job), library: Demo.library(jobs: [job]), calls: ["choosePrograms j \(Demo.manyFiles[0].path)"])
        try await check(.escape, in: .choose(job), library: Demo.library(jobs: [job]), calls: ["cancel j"])
    }

    @Test func returnOpensACopyAndEscapeNothing() async throws {
        try await check(.enter, in: .access(Demo.notepad, file: "/d/a.txt"), calls: ["openFile notepad /d/a.txt true"])
        try await check(.escape, in: .access(Demo.notepad, file: "/d/a.txt"), calls: [])
    }
}
