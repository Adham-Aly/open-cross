import AppKit
import CoreBindings
import SwiftUI
import Testing

@testable import OpenCrossKit

/// Sends real events to the library in a window that is never put on the screen.
@MainActor @Suite(.serialized) struct LibraryEvents {
    @Test func arrowKeysMoveTheSelection() async throws {
        // notepad steam+game / 7zip putty audacity / office tool add
        let page = await Page()
        #expect(page.model.selection == "notepad")
        for (key, target) in [
            (Page.Key.rightArrow, "steam"), (.rightArrow, "game"), (.downArrow, "audacity"), (.downArrow, HomeTarget.add), (.leftArrow, "tool"),
            (.upArrow, "putty"), (.leftArrow, "7zip"), (.upArrow, "notepad"), (.upArrow, "notepad"),
        ] {
            try await page.press(key)
            #expect(page.model.selection == target)
        }
        try await page.press(.rightArrow, modifiers: .command)
        #expect(page.model.selection == "notepad", "keys with Command belong to the menus")
        page.model.selection = nil
        try await page.press(.downArrow)
        #expect(page.model.selection == "notepad")
    }

    @Test func returnOpensAndSpaceShowsDetails() async throws {
        let page = await Page()
        page.model.selection = nil
        try await page.press(.carriageReturn)
        #expect(!page.core.calls.contains { $0.hasPrefix("open") }, "nothing is selected")
        page.model.selection = "putty"
        try await page.press(.carriageReturn)
        await eventually { page.core.calls.last == "openProgram putty" }
        #expect(!page.model.showsDetails)
        try await page.press(.space)
        #expect(page.model.showsDetails)
        try await page.press(.space)
        #expect(!page.model.showsDetails)
        page.model.showsDetails = true
        try await page.press(.escape)
        #expect(!page.model.showsDetails)
    }

    @Test func returnBringsARunningProgramForward() async throws {
        var running = Demo.notepad
        running.state = .running
        let page = await Page(Demo.library([running]))
        try await page.press(.carriageReturn)
        await eventually { page.core.calls.last == "openProgram notepad" }
    }

    @Test func returnOnAFailedJobShowsWhatHappened() async throws {
        let failed = Demo.job("j", "Paint", .failed, message: Demo.installerFailed("Paint"))
        let page = await Page(Demo.library(jobs: [failed]))
        #expect(page.model.selection == "j")
        try await page.press(.carriageReturn)
        #expect(page.model.showsDetails)
    }

    @Test func returnOnTheLastCardAddsAProgram() async throws {
        let page = await Page()
        page.model.selection = HomeTarget.add
        try await page.press(.carriageReturn)
        await eventually { page.core.calls.last?.hasPrefix("inspect") == true }
    }

    @Test func whatASearchHidesDoesNotOpen() async throws {
        let page = await Page(Demo.library(Demo.programs + [Demo.program("nine", "Nine")]))
        page.model.search = "nine"
        await page.settle()
        #expect(page.model.selection == "nine")
        page.model.selection = "notepad"
        try await page.press(.carriageReturn)
        #expect(page.core.calls == ["startup"])
        try await page.press(.rightArrow)
        #expect(page.model.selection == "nine")
        try await page.press(.carriageReturn)
        await eventually { page.core.calls.last == "openProgram nine" }
    }

    @Test func letterKeysSelectByName() async throws {
        let page = await Page()
        // The second letter has to follow within a second, which a Mac that is busy with builds may miss.
        for _ in 0..<50 where page.model.selection != "putty" {
            try await page.type("pu")
            if page.model.selection != "putty" { try await Task.sleep(for: .milliseconds(1100)) }
        }
        #expect(page.model.selection == "putty")
        try await Task.sleep(for: .milliseconds(1100))
        try await page.type("a")
        #expect(page.model.selection == "audacity", "after a moment a new name begins")
    }

    @Test func moreAndFewerWithTheKeyboard() async throws {
        let page = await Page(Demo.library(Demo.steam(games: 12)))
        page.model.selection = HomeTarget.more(of: "bottle-steam")
        try await page.press(.carriageReturn)
        #expect(page.model.expanded == ["bottle-steam"])
        #expect(page.model.selection == page.model.cards[0].others[5].id, "the first that was hidden")
        page.model.selection = HomeTarget.fewer(of: "bottle-steam")
        try await page.press(.carriageReturn)
        #expect(page.model.expanded.isEmpty)
        #expect(page.model.selection == "steam")
        // Selected from elsewhere, such as after a problem.
        page.model.selection = "steam-11"
        await page.settle()
        #expect(page.model.expanded == ["bottle-steam"])
    }

    @Test func theSelectionIsScrolledIntoSight() async throws {
        let page = await Page(Self.many)
        let top = try page.scroll.contentView.bounds.minY
        page.model.selection = "p50"
        await eventually { (try? page.isInSight("p50")) == true }
        page.model.selection = "p0"
        await eventually { (try? page.scroll.contentView.bounds.minY) == top }
    }

    @Test func onlyWhatCanBeSeenIsBuilt() async throws {
        let page = await Page(Self.many)
        AccessibilityTree.prepare()
        await page.settle()
        func built() -> [String] { page.words.filter { $0.hasPrefix("Program ") } }
        #expect(built().contains("Program 0"))
        #expect((9...18).contains(Set(built()).count), "\(built())")
        try await page.scroll(rows: 10)
        #expect(built().contains("Program 30"))
        #expect(!built().contains("Program 0"))
    }

    @Test func aProgramDroppedOnThePageIsAdded() async throws {
        let page = await Page()
        try await page.drag("/d/Paint Setup.exe", over: [CGPoint(x: 5, y: 590)])
        await eventually { page.core.calls.last == "inspect /d/Paint Setup.exe" }
    }

    @Test func aDocumentDroppedOnACardIsOpenedWithIt() async throws {
        let page = await Page()
        try await page.drag("/d/letter.txt", over: [CGPoint(x: 5, y: 590), page.middle(of: "7zip")])
        await eventually { page.core.calls.last == "openFile 7zip /d/letter.txt false" }
    }

    @Test func aDocumentDroppedOnARowIsOpenedWithItsProgram() async throws {
        let page = await Page(Demo.library([Demo.tide] + Demo.family(["Editor", "Server"])))
        try await page.drag("/d/letter.txt", over: [page.middle(of: "tide"), page.middle(of: "Server")])
        await eventually { page.core.calls.last == "openFile Server /d/letter.txt false" }
    }

    @Test func anInstallerDroppedOnACardGoesIntoItsProgram() async throws {
        let page = await Page()
        try await page.drag("/d/Expansion Setup.exe", over: [page.middle(of: "notepad")])
        await eventually { page.model.program("notepad")?.canUndoInstall == true }
        #expect(page.core.calls.contains("dropOn notepad /d/Expansion Setup.exe"))
        #expect(page.model.sheet == nil && page.model.shownJobs.allSatisfy { $0.program == "notepad" })
    }

    private static let many = Demo.library((0..<60).map { Demo.program("p\($0)", "Program \($0)", lastOpened: UInt64(1000 - $0)) })

    @Test func cardsAreFoundWhereTheyWereScrolledTo() async throws {
        let page = await Page(Self.many)
        try await page.scroll(rows: 2)
        try await page.drag("/d/letter.txt", over: [CGPoint(x: 100, y: 80)])
        await eventually { page.core.calls.last == "openFile p6 /d/letter.txt false" }
    }

    @Test func theDetailsTakeADocumentForTheirProgram() async throws {
        let page = await Page(size: CGSize(width: 280, height: 600)) { Inspector() }
        page.model.selection = "7zip"
        page.model.showsDetails = true
        await page.settle()
        try await page.drag("/d/letter.txt", over: [CGPoint(x: 100, y: 300)])
        await eventually { page.core.calls.last == "openFile 7zip /d/letter.txt false" }
    }

    @Test func theDetailsOfAnotherProgramBeginAtTheirTop() async throws {
        let page = await Page(size: CGSize(width: 280, height: 300)) { Inspector() }
        page.model.showsDetails = true
        page.model.selection = "7zip"
        await page.settle()
        let top = try page.scroll.contentView.bounds.minY
        try await page.scroll(rows: 1)
        #expect(try page.scroll.contentView.bounds.minY > top)
        page.model.selection = "notepad"
        await eventually { (try? page.scroll.contentView.bounds.minY) == top }
    }

    /// The details of one program take over the views of another.
    @Test func aBusyButtonIsBusyForItsProgramOnly() async throws {
        let (wait, end) = AsyncStream.makeStream(of: Void.self)
        var presses = 0
        struct Buttons: View {
            let page: String
            let press: @MainActor () async -> Void
            var body: some View { AsyncButton("Go", action: press).environment(\.page, page) }
        }
        let press: @MainActor () async -> Void = {
            presses += 1
            for await _ in wait {}
        }
        let host = NSHostingView(rootView: Buttons(page: "a", press: press))
        let window = OffscreenWindow(host, size: CGSize(width: 200, height: 100))
        AccessibilityTree.prepare()
        @discardableResult func button(isEnabled: Bool, sourceLocation: SourceLocation = #_sourceLocation) async -> AccessibilityTree.Element? {
            var found: AccessibilityTree.Element?
            await eventually(sourceLocation: sourceLocation) {
                window.layoutIfNeeded()
                found = AccessibilityTree(window).elements.first { $0.words == "Go" && $0.isEnabled == isEnabled }
                return found != nil
            }
            return found
        }
        #expect(await button(isEnabled: true)?.object.accessibilityPerformPress?() == true)
        await button(isEnabled: false)
        host.rootView = Buttons(page: "b", press: press)
        await button(isEnabled: true)
        host.rootView = Buttons(page: "a", press: press)
        await button(isEnabled: false)
        end.finish()
        await button(isEnabled: true)
        #expect(presses == 1)
    }

    @Test func findGoesBackToTheSearchField() async throws {
        let fixture = await Fixture(Demo.library(Demo.programs + [Demo.program("nine", "Ninth")]))
        let host = NSHostingView(rootView: RootView().environment(fixture.model))
        host.sceneBridgingOptions = [.title, .toolbars]
        let window = OffscreenWindow(host, size: CGSize(width: 900, height: 700))
        func shows(_ what: Comment, sourceLocation: SourceLocation = #_sourceLocation, _ condition: () -> Bool) async {
            await eventually(what, sourceLocation: sourceLocation) {
                window.layoutIfNeeded()
                window.displayIfNeeded()
                return condition()
            }
        }
        await shows("the search field") { window.toolbar?.items.isEmpty == false }
        fixture.model.isSearching = true
        await shows("the keyboard in it") { window.firstResponder is NSTextView }
        fixture.model.search = "note"
        window.makeFirstResponder(nil)
        await shows("the end of it") { !fixture.model.isSearching }
        fixture.model.isSearching = true
        await shows("the keyboard in it again") { window.firstResponder is NSTextView }
        #expect(fixture.model.search == "note")

        // As Escape does: the keyboard goes back to the cards.
        window.makeFirstResponder(nil)
        await shows("the keyboard at the cards") { !fixture.model.isSearching && window.firstResponder !== window }
    }

    /// What has no room is moved into a menu behind the toolbar.
    @Test func theSmallestWindowHasRoomForEveryButton() async throws {
        let fixture = await Fixture(Demo.library(Demo.programs + [Demo.program("nine", "Ninth")]))
        fixture.model.showsDetails = true
        let host = NSHostingView(rootView: RootView().environment(fixture.model))
        host.sceneBridgingOptions = [.title, .toolbars]
        let window = OffscreenWindow(
            host, size: RootView.minimumSize, styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView])
        await eventually("a button has no room") {
            window.layoutIfNeeded()
            window.displayIfNeeded()
            let seen = Set((window.toolbar?.visibleItems ?? []).map(\.itemIdentifier))
            let buttons = window.toolbar?.items.filter { [Strings.Shell.add, Strings.Shell.hideDetails].contains($0.label) } ?? []
            return buttons.count == 2 && buttons.allSatisfy { seen.contains($0.itemIdentifier) }
        }
    }

    @Test func aDragThatLeavesDoesNothing() async throws {
        let page = await Page()
        try await page.drag("/d/Paint Setup.exe", over: [page.middle(of: "notepad")], drops: false)
        #expect(page.core.calls == ["startup", "look /d/Paint Setup.exe"])
    }
}

/// The cards, or another part of the library, in a window of its own.
@MainActor private final class Page {
    enum Key: UInt16 {
        case carriageReturn = 36, space = 49, escape = 53, leftArrow = 123, rightArrow, downArrow, upArrow

        var characters: String {
            switch self {
            case .carriageReturn: "\r"
            case .space: " "
            case .escape: "\u{1B}"
            case .leftArrow: "\u{F702}"
            case .rightArrow: "\u{F703}"
            case .downArrow: "\u{F701}"
            case .upArrow: "\u{F700}"
            }
        }
    }

    let fixture: Fixture
    private let window: NSWindow
    /// Kept, because what was dropped is read later.
    private var drags: [FileDrag] = []
    var model: AppModel { fixture.model }
    var core: RecordingCore { fixture.core }

    init(
        _ library: Library = Demo.library(), size: CGSize = CGSize(width: 860, height: 600),
        @ViewBuilder content: () -> some View = { HomeGrid() }
    ) async {
        fixture = await Fixture(library)
        window = OffscreenWindow(NSHostingView(rootView: content().environment(fixture.model)), size: size, styleMask: .borderless)
        await settle()
    }

    /// Where a card or a row is seen.
    func middle(of target: String) throws -> CGPoint {
        let width = window.frame.width
        let plan = CardPlan(model.cards, expanded: model.expanded, hasAdd: model.searchText.isEmpty, width: width)
        let frame = try #require(plan.target(target)).frame
        return CGPoint(x: frame.midX, y: frame.midY - (try scroll).contentView.bounds.minY)
    }

    func isInSight(_ target: String) throws -> Bool { try window.contentView?.bounds.contains(middle(of: target)) ?? false }

    var words: [String] { AccessibilityTree(window).elements.map(\.words) }

    func settle() async {
        for _ in 0..<3 {
            window.layoutIfNeeded()
            window.displayIfNeeded()
            try? await Task.sleep(for: .milliseconds(20))
        }
    }

    func press(_ key: Key, modifiers: NSEvent.ModifierFlags = []) async throws {
        let isArrow = key.rawValue >= Key.leftArrow.rawValue
        try send(key.characters, key.rawValue, isArrow ? modifiers.union([.numericPad, .function]) : modifiers)
        await settle()
    }

    func type(_ letters: String) async throws {
        // Which key it is does not matter to anybody who reads the characters.
        for letter in letters { try send(String(letter), 0, []) }
        await settle()
    }

    private func send(_ characters: String, _ code: UInt16, _ modifiers: NSEvent.ModifierFlags) throws {
        window.sendEvent(
            try #require(
                NSEvent.keyEvent(
                    with: .keyDown, location: .zero, modifierFlags: modifiers, timestamp: ProcessInfo.processInfo.systemUptime,
                    windowNumber: window.windowNumber, context: nil, characters: characters, charactersIgnoringModifiers: characters,
                    isARepeat: false, keyCode: code)))
    }

    var scroll: NSScrollView {
        get throws {
            func find(in view: NSView) -> NSScrollView? { view as? NSScrollView ?? view.subviews.lazy.compactMap(find).first }
            return try #require(window.contentView.flatMap(find))
        }
    }

    func scroll(rows: Int) async throws {
        let view = try scroll
        view.contentView.scroll(to: CGPoint(x: 0, y: CGFloat(rows) * (CardShape.height + CardShape.gap)))
        view.reflectScrolledClipView(view.contentView)
        await settle()
    }

    /// Drags a file to these places one after another and lets go of it, or leaves.
    func drag(_ path: String, over places: [CGPoint], drops: Bool = true) async throws {
        let drag = FileDrag(path, over: window)
        drags.append(drag)
        for place in places {
            try drag.move(to: place)
            await settle()
        }
        if drops { drag.drop() } else { drag.leave() }
        await settle()
    }
}
