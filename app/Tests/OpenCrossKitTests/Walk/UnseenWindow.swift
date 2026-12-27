import AppKit

/// A window that is there for macOS, since SwiftUI obeys clicks only then, but transparent and beside every screen.
final class UnseenWindow: NSWindow {
    private(set) var ourSheet: NSWindow?
    private var ended: ((NSApplication.ModalResponse) -> Void)?

    init(_ content: NSView, size: CGSize) {
        NSApplication.shared.setActivationPolicy(.prohibited)
        everythingIsUnseen
        super.init(
            contentRect: CGRect(origin: .zero, size: size), styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
            backing: .buffered, defer: false)
        isReleasedWhenClosed = false
        contentView = content
        setContentSize(size)
        orderBack(nil)
    }

    override var isMainWindow: Bool { true }
    override var attachedSheet: NSWindow? { ourSheet }
    override var sheets: [NSWindow] { ourSheet.map { [$0] } ?? [] }

    override func beginSheet(_ sheet: NSWindow, completionHandler: ((NSApplication.ModalResponse) -> Void)?) {
        ourSheet = sheet
        ended = completionHandler
        // The buttons of an alert end what macOS began, which is nothing here.
        if completionHandler != nil, sheet is NSPanel, let content = sheet.contentView { takeOver(buttonsIn: content) }
        sheet.orderBack(nil)
    }
    override func beginCriticalSheet(_ sheet: NSWindow, completionHandler: ((NSApplication.ModalResponse) -> Void)?) {
        beginSheet(sheet, completionHandler: completionHandler)
    }
    private func takeOver(buttonsIn view: NSView) {
        if let button = view as? NSButton { (button.target, button.action) = (self, #selector(endAlert)) }
        view.subviews.forEach(takeOver)
    }
    @objc private func endAlert(_ button: NSButton) {
        if let ourSheet { endSheet(ourSheet, returnCode: NSApplication.ModalResponse(button.tag)) }
    }
    override func endSheet(_ sheet: NSWindow) { endSheet(sheet, returnCode: .stop) }
    override func endSheet(_ sheet: NSWindow, returnCode: NSApplication.ModalResponse) {
        guard sheet === ourSheet else { return }
        ourSheet = nil
        sheet.orderOut(nil)
        let ended = ended
        self.ended = nil
        ended?(returnCode)
    }
}

/// From the first use on this holds for every window of the process, whoever makes it. Each believes to have the keyboard, and
/// none can take it from the person at the Mac.
@MainActor private let everythingIsUnseen: Void = {
    typealias Order = @convention(c) (NSWindow, Selector, Int, Int) -> Void
    let selector = #selector(NSWindow.order(_:relativeTo:))
    if let method = class_getInstanceMethod(NSWindow.self, selector) {
        let order = unsafeBitCast(method_getImplementation(method), to: Order.self)
        let unseen: @convention(block) (NSWindow, Int, Int) -> Void = { window, place, other in
            window.alphaValue = 0
            window.ignoresMouseEvents = true
            window.setFrameOrigin(CGPoint(x: -20_000, y: -20_000))
            order(window, selector, place, other)
        }
        method_setImplementation(method, imp_implementationWithBlock(unseen))
    }
    // A click into an app that is not active only brings it forward.
    let yes: @convention(block) (AnyObject) -> Bool = { _ in true }
    for method in [
        class_getInstanceMethod(NSWindow.self, #selector(getter: NSWindow.isKeyWindow)),
        class_getInstanceMethod(NSApplication.self, #selector(getter: NSApplication.isActive)),
    ] {
        if let method { method_setImplementation(method, imp_implementationWithBlock(yes)) }
    }
}()
