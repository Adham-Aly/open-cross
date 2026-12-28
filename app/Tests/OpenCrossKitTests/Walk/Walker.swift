import AppKit
import SwiftUI
import Testing

@testable import OpenCrossKit

/// Obeys one command at a time.
@MainActor final class Walker {
    static let help = """
        look                     a picture of the window, and everything in it as text with its place
        click "Words"  click X Y       double "Words"  double X Y
        click "Play" on "Words"  the button of a card or row, which has no line of its own in `look`
        act "Action" on "Words"  one of the further actions that `look` names, as in the menu of a card
        menu "Words"  menu X Y   what the right mouse button offers there. On a card it is the menu of its button with three dots
        pick "Item" in "Words"   an item of that menu, or of a pop-up button
        scroll POINTS at X Y     down, or up with a minus: what lies further than the window's edge cannot be clicked
        type TEXT                key return|space|esc|tab|delete|up|down|left|right
        drop PATH                on the middle of the window       drop PATH on "Words"
        drop PATH + PATH         several at once, also with on "Words"
        choose PATH              answers the file panel            choose PATH + PATH     choose nothing
        open settings|help|acknowledgements     another window of the app, in front until `close`
        close                    the window opened last, that of an update, or the small one of a round ? button, which a click elsewhere also closes
        dark   light             how the app looks from now on
        size WIDTH HEIGHT        of the main window
        wait SECONDS             stop
        restart                  as if the app was quit and opened again      restart 27.2      on this macOS from now on
        offline                  the app gets nothing from the internet      online      it does again
        Places count in points from the top left corner of the window or of the sheet in front.
        """
    private static let keys: [String: (String, UInt16)] = [
        "return": ("\r", 36), "space": (" ", 49), "esc": ("\u{1B}", 53), "tab": ("\t", 48), "delete": ("\u{7F}", 51),
        "left": ("\u{F702}", 123), "right": ("\u{F703}", 124), "down": ("\u{F701}", 125), "up": ("\u{F700}", 126),
    ]

    private let model: AppModel
    private let updates: Updates?
    private let desktop: WalkDesktop
    private let pictures: URL
    private let main: UnseenWindow
    /// Settings or a page of the Help menu.
    private var other: UnseenWindow?
    private var window: UnseenWindow { other ?? main }
    /// Where the button of the small window with help is.
    private var lastClick = CGPoint.zero
    /// Kept, because what was dropped is read later.
    private var drags: [FileDrag] = []
    private var looks = 0, clicks = 0
    private let clicked = NSHashTable<NSWindow>.weakObjects()

    init(_ model: AppModel, updates: Updates? = nil, desktop: WalkDesktop, pictures: URL) {
        self.model = model
        self.updates = updates
        self.desktop = desktop
        self.pictures = pictures
        AccessibilityTree.prepare()
        let host = NSHostingView(rootView: RootView().environment(model).environment(updates).captured(as: CaptureStyle()))
        host.sceneBridgingOptions = [.title, .toolbars]
        main = UnseenWindow(host, size: CGSize(width: 860, height: 600))
    }

    private var front: NSWindow { popover ?? update ?? window.ourSheet ?? window }

    /// The window that says that there is a newer version, and how far an update is.
    private var update: NSWindow? { NSApp.windows.last { $0.isVisible && $0.title == Strings.Update.window } }

    /// The small window that a round button with a question mark opens.
    private var popover: NSWindow? { NSApp.windows.last { $0.isVisible && "\(type(of: $0))".contains("Popover") } }

    private func show(_ page: some View) {
        close()
        let host = NSHostingView(rootView: page.environment(model).captured(as: CaptureStyle()))
        other = UnseenWindow(host, size: host.fittingSize)
    }

    /// Quits the app.
    func end() async {
        await updates?.end()
        close()
        main.contentView = nil
        main.toolbar = nil
        main.close()
        await model.close()
    }

    private func close() {
        if let small = popover ?? update { return small.close() }
        other?.contentView = nil
        other?.close()
        other = nil
    }

    /// macOS leaves the title bar of a sheet out when it shows one. Here it is still there, above the content.
    private func size(of shown: NSWindow) -> CGSize {
        shown === window ? shown.frame.size : shown.contentView?.frame.size ?? shown.frame.size
    }

    func turn() async {
        for shown in Set([main, window, front]) {
            shown.layoutIfNeeded()
            if let content = shown.contentView { OffscreenRun.removeGlass(in: content) }
            shown.displayIfNeeded()
        }
        try? await Task.sleep(for: .milliseconds(20))
    }

    private func settle() async { for _ in 0..<15 { await turn() } }

    // MARK: Commands

    func obey(_ line: String) async throws -> String {
        let parts = line.split(separator: " ", maxSplits: 1).map(String.init)
        let rest = parts.count > 1 ? parts[1].trimmingCharacters(in: .whitespaces) : ""
        switch parts.first {
        case "look": return try await look()
        case "click": try await click(rest, times: 1)
        case "double": try await click(rest, times: 2)
        case "scroll": try scroll(rest)
        case "act": try await act(rest)
        case "menu": return try lines(of: contextMenu(at: place(rest))).joined(separator: "\n")
        case "pick": try pick(rest)
        case "type": for letter in rest { try key(String(letter), 0) }
        case "key":
            guard let (characters, code) = Self.keys[rest] else { throw TestingError(description: "no key \(rest)\n\(Self.help)") }
            // macOS itself closes the small window.
            if rest == "esc", popover != nil { close() } else { try key(characters, code) }
        case "drop": try await drop(rest)
        case "choose": try desktop.answer(rest == "nothing" ? [] : try existingFiles(rest))
        case "open":
            switch rest {
            case "settings": show(SettingsPane())
            case "help": show(HelpPage())
            case "acknowledgements": show(AcknowledgementsPage())
            default: throw TestingError(description: "expected open settings, open help or open acknowledgements")
            }
        case "close": close()
        // What `oc_model::OFFLINE` is in the core.
        case "offline": setenv("OPENCROSS_OFFLINE", "1", 1)
        case "online": unsetenv("OPENCROSS_OFFLINE")
        case "dark": NSApp.appearance = NSAppearance(named: .darkAqua)
        case "light": NSApp.appearance = NSAppearance(named: .aqua)
        case "size":
            let numbers = rest.split(separator: " ").compactMap { Double($0) }
            guard numbers.count == 2 else { throw TestingError(description: "expected size WIDTH HEIGHT") }
            let least = RootView.minimumSize
            main.setContentSize(CGSize(width: max(numbers[0], least.width), height: max(numbers[1], least.height)))
        case "wait":
            let end = ContinuousClock.now + .seconds(Double(rest) ?? 1)
            while ContinuousClock.now < end { await turn() }
        default: return Self.help
        }
        await settle()

        return "ok" + whatHappened()
    }

    private func existingFiles(_ text: String) throws -> [String] { try text.components(separatedBy: " + ").map(existing) }

    private func existing(_ path: String) throws -> String {
        guard FileManager.default.fileExists(atPath: path) else { throw TestingError(description: "there is no \(path)") }
        return path
    }

    private func whatHappened() -> String {
        var lines = desktop.takeNews().map { "- \($0)" }
        if let alert { lines.append("An alert is over the sheet: \(words(of: alert))") }
        if let panel = desktop.panel { lines.append("A file panel is open and says: \(panel) Answer with: choose PATH, or choose nothing") }
        return lines.map { "\n\($0)" }.joined()
    }

    /// `"First" word "Second"`, or one name without quotes.
    private func names(in text: String, joinedBy word: String) throws -> (String, String) {
        let parts = text.split(separator: "\"", omittingEmptySubsequences: true).map(String.init)
        guard parts.count == 3, parts[1].trimmingCharacters(in: .whitespaces) == word else {
            throw TestingError(description: "expected \"…\" \(word) \"…\"")
        }
        return (parts[0], parts[2])
    }

    // MARK: Finding

    private static let onlyRead: Set<NSAccessibility.Role> = [.staticText, NSAccessibility.Role(rawValue: "AXHeading")]

    private func control(_ words: String) throws -> AccessibilityTree.Element {
        let wanted = words.trimmingCharacters(in: CharacterSet(charactersIn: "\""))
        let all = AccessibilityTree(front).elements
        let found = all.first { $0.words == wanted && $0.isEnabled && !Self.onlyRead.contains($0.role) } ?? all.first { $0.words == wanted }
        guard let found else { throw TestingError(description: "nothing is called “\(wanted)”. Use look.") }
        guard found.isEnabled else { throw TestingError(description: "“\(wanted)” is off") }
        return found
    }

    /// Counted from the top left corner.
    private func frame(of element: AccessibilityTree.Element) -> CGRect? {
        guard let onScreen = element.object.accessibilityFrame?(), !onScreen.isEmpty else { return nil }
        let frame = front.convertFromScreen(onScreen)
        return CGRect(x: frame.minX, y: size(of: front).height - frame.maxY, width: frame.width, height: frame.height)
    }

    private func place(_ text: String) throws -> CGPoint {
        let numbers = text.split(whereSeparator: { " ,".contains($0) }).compactMap { Double($0) }
        if numbers.count == 2 { return CGPoint(x: numbers[0], y: numbers[1]) }
        guard let frame = frame(of: try control(text)) else { throw TestingError(description: "\(text) has no place") }
        return CGPoint(x: frame.midX, y: frame.midY)
    }

    // MARK: Doing

    /// The button at the right of a card or row. VoiceOver presses it by pressing the card.
    private func placeOfButton(_ text: String) throws -> CGPoint {
        let (title, words) = try names(in: text, joinedBy: "on")
        guard let program = model.library.programs.first(where: { $0.name == words && $0.shown }), let card = frame(of: try control(words)) else {
            throw TestingError(description: "“\(words)” is no program with a card")
        }
        let shown = model.asShown(program)
        let offered = shown.state == .running ? Strings.Home.show : shown.isBusy ? Strings.Home.opening : Strings.LibraryPage.title(of: .open, on: shown)
        guard title == offered, shown.state != .starting else { throw TestingError(description: "“\(words)” says “\(offered)”") }
        return CGPoint(x: card.maxX - 40, y: card.height == CardShape.height ? card.maxY - 29 : card.midY)
    }

    /// An alert over a sheet. macOS shows it on the sheet, which here is no window that can carry one.
    private var alert: Failure? { model.sheet == nil ? nil : model.failure }

    private func click(_ target: String, times: Int) async throws {
        if let alert {
            let title = target.trimmingCharacters(in: CharacterSet(charactersIn: "\""))
            guard let button = model.buttons(for: alert).first(where: { $0.title == title }) else {
                throw TestingError(description: "an alert is in front: \(words(of: alert))")
            }
            return await model.answer(alert, with: button.action)
        }
        if popover != nil, (try? place(target)) == nil { close(); await settle() }
        let place = try target.contains("\" on \"") ? placeOfButton(target) : place(target)
        let window = front
        if popover == nil { lastClick = place }
        guard CGRect(origin: .zero, size: size(of: window)).contains(place) else {
            throw TestingError(description: "that place is outside the window: scroll or make it visible first")
        }
        // The card for adding is a menu with other buttons on it: what is smaller lies on top.
        let controls: [AccessibilityTree.Element] = AccessibilityTree(window).elements.filter {
            [.button, .link, .popUpButton, .menuButton].contains($0.role) && frame(of: $0)?.contains(place) == true
        }
        func area(_ element: AccessibilityTree.Element) -> CGFloat { frame(of: element).map { $0.width * $0.height } ?? .infinity }
        if let hit = controls.min(by: { area($0) < area($1) }), [.popUpButton, .menuButton].contains(hit.role) {
            throw TestingError(description: "a menu cannot be shown here: use pick, or menu on its card")
        }
        // The first click into a window that is not in front never deletes anything: macOS takes it as the one that brings it there.
        // For a person it is in front, so one into a corner with nothing in it goes ahead.
        if !clicked.contains(window) {
            clicked.add(window)
            try await click(at: CGPoint(x: size(of: window).width - 2, y: size(of: window).height - 2), in: window, times: 1)
        }
        try await click(at: place, in: window, times: times)
    }

    private func click(at place: CGPoint, in window: NSWindow, times: Int) async throws {
        for count in 1...times {
            clicks += 1
            let events = [NSEvent.EventType.leftMouseDown, .leftMouseUp].compactMap { type in
                NSEvent.mouseEvent(
                    with: type, location: CGPoint(x: place.x, y: size(of: window).height - place.y), modifierFlags: [],
                    timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil, eventNumber: clicks,
                    clickCount: count, pressure: type == .leftMouseDown ? 1 : 0)
            }
            for event in events {
                NSApp.sendEvent(event)
                // Drawing in between would take too long for a double click.
                try await Task.sleep(for: .milliseconds(10))
            }
            await turn()
        }
    }

    private func words(of alert: Failure) -> String {
        "“\(alert.message.title)” \(alert.message.body) Click one of its buttons: "
            + model.buttons(for: alert).map { "\"\($0.title)\"" }.joined(separator: ", ")
    }

    private func scroll(_ text: String) throws {
        let numbers = text.split(separator: " ").compactMap { Double($0) }
        guard numbers.count == 3, let content = front.contentView else { throw TestingError(description: "expected scroll POINTS at X Y") }
        let place = CGPoint(x: numbers[1], y: size(of: front).height - numbers[2])
        func find(in view: NSView) -> NSScrollView? {
            guard view.convert(view.bounds, to: nil).contains(place) else { return nil }
            return view.subviews.reversed().lazy.compactMap(find).first ?? view as? NSScrollView
        }
        guard let clip = find(in: content)?.contentView else { throw TestingError(description: "nothing scrolls there") }
        clip.scroll(to: clip.constrainBoundsRect(clip.bounds.offsetBy(dx: 0, dy: numbers[0])).origin)
        clip.enclosingScrollView?.reflectScrolledClipView(clip)
    }

    private func key(_ characters: String, _ code: UInt16) throws {
        let flags: NSEvent.ModifierFlags = code >= 123 ? [.numericPad, .function] : []
        for type in [NSEvent.EventType.keyDown, .keyUp] {
            let event = NSEvent.keyEvent(
                with: type, location: .zero, modifierFlags: flags, timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: front.windowNumber, context: nil, characters: characters, charactersIgnoringModifiers: characters,
                isARepeat: false, keyCode: code)
            guard let event else { continue }
            // As in the app: a default button takes Return before anybody else.
            if type == .keyDown, front.performKeyEquivalent(with: event) { return }
            front.sendEvent(event)
        }
    }

    private func act(_ text: String) async throws {
        let (action, words) = try names(in: text, joinedBy: "on")
        let actions = actions(of: try control(words))
        guard let found = actions.first(where: { $0.name == action }) else {
            throw TestingError(description: "“\(words)” offers \(actions.map(\.name))")
        }
        if let handler = found.handler { _ = handler() } else { _ = (found.target as AnyObject?)?.perform(found.selector, with: found) }
    }

    private func actions(of element: AccessibilityTree.Element) -> [NSAccessibilityCustomAction] {
        (element.object.accessibilityCustomActions?() ?? nil) ?? []
    }

    private func pick(_ text: String) throws {
        let (item, words) = try names(in: text, joinedBy: "in")
        let menu = try popUp(of: try control(words))?.menu ?? contextMenu(at: place(words))
        menu.update()
        let index = menu.indexOfItem(withTitle: item)
        guard index >= 0 else { throw TestingError(description: "“\(words)” offers \(menu.items.map(\.title))") }
        guard menu.items[index].isEnabled else { throw TestingError(description: "“\(item)” is off") }
        menu.performActionForItem(at: index)
    }

    /// Asked for, never shown: a menu on the screen would take the mouse and the keyboard.
    private func contextMenu(at place: CGPoint) throws -> NSMenu {
        let window = front
        let location = CGPoint(x: place.x, y: size(of: window).height - place.y)
        clicks += 1
        let event = NSEvent.mouseEvent(
            with: .rightMouseDown, location: location, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: window.windowNumber, context: nil, eventNumber: clicks, clickCount: 1, pressure: 1)
        guard let event, let content = window.contentView else { throw TestingError(description: "no window") }
        var view = content.hitTest(content.superview?.convert(location, from: nil) ?? location)
        while let asked = view {
            if let menu = asked.menu(for: event) {
                asked.willOpenMenu(menu, with: event)
                menu.update()
                return menu
            }
            view = asked.superview
        }
        throw TestingError(description: "there is no menu")
    }

    private func lines(of menu: NSMenu) -> [String] {
        menu.items.map { $0.isSeparatorItem ? "  ---" : "  \($0.title)\($0.isEnabled ? "" : " (off)")\($0.state == .on ? " (ticked)" : "")" }
    }

    private func popUp(of element: AccessibilityTree.Element) -> NSPopUpButton? {
        element.object as? NSPopUpButton ?? (element.object as? NSPopUpButtonCell)?.controlView as? NSPopUpButton
    }

    private func drop(_ text: String) async throws {
        let front = window.ourSheet ?? window
        var path = text, place = CGPoint(x: front.frame.width / 2, y: front.frame.height / 2)
        if let on = text.range(of: " on \"") {
            path = String(text[..<on.lowerBound])
            place = try self.place(String(text[on.upperBound...]))
        }
        let drag = FileDrag(try existingFiles(path), over: front)
        guard drag.isTaken(at: place) else { throw TestingError(description: "a sheet is open that takes no files") }
        drags.append(drag)
        try drag.move(to: place)
        for _ in 0..<5 { await turn() }
        drag.drop()
    }

    // MARK: Looking

    private func look() async throws -> String {
        await settle()
        looks += 1
        let picture = pictures.appending(path: "look-\(looks).png")
        try draw(to: picture)
        let title =
            update != nil && popover == nil ? "The window of the update is in front of the main one:" : popover != nil ? "A small window with help is open:" : window.ourSheet != nil ? "A sheet or alert is in front of the window:" : "The window:"
        var lines = [picture.path + whatHappened(), title]
        for element in AccessibilityTree(front).elements {
            var line = String(repeating: "  ", count: element.depth + 1) + "\(element.role.rawValue.dropFirst(2)) “\(element.words)”"
            let value = AccessibilityTree.text("accessibilityValue", of: element.object) ?? ""
            if !value.isEmpty, value != element.words { line += " = “\(value)”" }
            if let number = number(of: element) {
                line += Self.ticks.contains(element.role) ? number == 0 ? " is not ticked" : " is ticked" : " = \(number)"
            }
            if !element.isEnabled, !Self.frames.contains(element.role) { line += " (cannot be used)" }
            if element.object.isAccessibilitySelected?() == true { line += " (selected)" }
            if let frame = frame(of: element) { line += " at \(Int(frame.midX)) \(Int(frame.midY))" }
            let actions = actions(of: element).map(\.name)
            if !actions.isEmpty { line += " actions: \(actions.joined(separator: ", "))" }
            if let menu = popUp(of: element)?.menu { line += " items: \(menu.items.map(\.title).joined(separator: ", "))" }
            lines.append(line)
        }
        return lines.joined(separator: "\n")
    }

    private static let frames: Set<NSAccessibility.Role> = [.group, .splitGroup, .splitter, .scrollArea]
    private static let ticks: Set<NSAccessibility.Role> = [.checkBox, .radioButton, NSAccessibility.Role(rawValue: "AXSwitch")]

    /// Of a tick, a switch or a progress bar.
    private func number(of element: AccessibilityTree.Element) -> Double? {
        let selector = NSSelectorFromString("accessibilityValue")
        guard element.object.responds(to: selector) else { return nil }
        return (element.object.perform(selector)?.takeUnretainedValue() as? NSNumber)?.doubleValue
    }

    /// The window, darker behind a sheet, which stands where macOS would show it.
    private func draw(to file: URL) throws {
        var result = Result<Void, any Error>.success(())
        NSApp.effectiveAppearance.performAsCurrentDrawingAppearance {
            MainActor.assumeIsolated { result = Result { try drawAsShown(to: file) } }
        }
        try result.get()
    }

    private func drawAsShown(to file: URL) throws {
        let size = window.frame.size
        guard let canvas = Self.bitmap(size) else { throw TestingError(description: "nothing to draw") }
        let back = try Self.picture(of: window)
        let sheet = try window.ourSheet.map { (try Self.picture(of: $0, onlyContent: true), self.size(of: $0)) }
        NSGraphicsContext.saveGraphicsState()
        defer { NSGraphicsContext.restoreGraphicsState() }
        NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: canvas)
        back.draw(in: CGRect(origin: .zero, size: size))
        if let (picture, own) = sheet {
            NSColor.black.withAlphaComponent(0.3).setFill()
            CGRect(origin: .zero, size: size).fill(using: .sourceOver)
            let place = CGRect(x: (size.width - own.width) / 2, y: min((size.height - own.height) / 2, size.height - own.height), width: own.width, height: own.height)
            NSColor.windowBackgroundColor.setFill()
            place.fill()
            picture.draw(in: place, from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: false, hints: nil)
        }
        if let popover { try draw(popover, on: size) }
        if let update {
            let own = update.frame.size
            let place = CGRect(x: (size.width - own.width) / 2, y: (size.height - own.height) / 2, width: own.width, height: own.height)
            try Self.picture(of: update).draw(in: place, from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: false, hints: nil)
        }
        NSGraphicsContext.current?.flushGraphics()
        guard let png = canvas.representation(using: .png, properties: [:]) else { throw TestingError(description: "no PNG") }
        try png.write(to: file, options: .atomic)
    }

    /// Below the button that opened it, as macOS places it.
    private func draw(_ popover: NSWindow, on size: CGSize) throws {
        let picture = try Self.picture(of: popover, onlyContent: true), own = self.size(of: popover)
        let place = CGRect(
            x: min(max(lastClick.x - own.width / 2, 8), max(size.width - own.width - 8, 8)),
            y: max(size.height - lastClick.y - own.height - 14, 8), width: own.width, height: own.height)
        let shape = NSBezierPath(roundedRect: place, xRadius: 12, yRadius: 12)
        NSColor.windowBackgroundColor.setFill()
        shape.fill()
        picture.draw(in: place, from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: false, hints: nil)
        NSColor.gray.setStroke()
        shape.stroke()
    }

    private static func bitmap(_ size: CGSize) -> NSBitmapImageRep? {
        let bitmap = NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: Int(size.width * 2), pixelsHigh: Int(size.height * 2), bitsPerSample: 8,
            samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)
        bitmap?.size = size
        return bitmap
    }

    private static func picture(of window: NSWindow, onlyContent: Bool = false) throws -> NSBitmapImageRep {
        guard let view = onlyContent ? window.contentView : window.contentView?.superview ?? window.contentView, let bitmap = bitmap(view.bounds.size) else {
            throw TestingError(description: "nothing to draw")
        }
        view.cacheDisplay(in: view.bounds, to: bitmap)
        return bitmap
    }
}
