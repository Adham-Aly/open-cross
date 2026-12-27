import AppKit
import Testing

/// Acts as the front window does and never is one. Its sheets are kept off the screen as well.
final class OffscreenWindow: NSWindow {
    init(_ content: NSView, size: CGSize, styleMask: NSWindow.StyleMask = .titled) {
        // No Dock icon, no menu bar, and never in front.
        NSApplication.shared.setActivationPolicy(.prohibited)
        windowsAreAway
        super.init(contentRect: CGRect(origin: .zero, size: size), styleMask: styleMask, backing: .buffered, defer: false)
        isReleasedWhenClosed = false
        contentView = content
        setContentSize(size)
    }

    private(set) var ourSheet: NSWindow?
    private var ended: ((NSApplication.ModalResponse) -> Void)?

    /// SwiftUI presents nothing over a window that is not there.
    override var isVisible: Bool { true }
    override var isKeyWindow: Bool { true }
    override var isMainWindow: Bool { true }
    override var attachedSheet: NSWindow? { ourSheet }
    override var sheets: [NSWindow] { ourSheet.map { [$0] } ?? [] }

    override func beginSheet(_ sheet: NSWindow, completionHandler: ((NSApplication.ModalResponse) -> Void)?) {
        ourSheet = sheet
        ended = completionHandler
    }
    override func beginCriticalSheet(_ sheet: NSWindow, completionHandler: ((NSApplication.ModalResponse) -> Void)?) {
        beginSheet(sheet, completionHandler: completionHandler)
    }
    override func endSheet(_ sheet: NSWindow) { endSheet(sheet, returnCode: .stop) }
    override func endSheet(_ sheet: NSWindow, returnCode: NSApplication.ModalResponse) {
        guard sheet === ourSheet else { return }
        ourSheet = nil
        let ended = ended
        self.ended = nil
        ended?(returnCode)
    }
}

/// From the first use on, no window of this process is put on the screen, whoever asks: SwiftUI makes some itself.
@MainActor private let windowsAreAway: Void = {
    let nothing: @convention(block) (NSWindow, Int, Int) -> Void = { _, _, _ in }
    guard let order = class_getInstanceMethod(NSWindow.self, #selector(NSWindow.order(_:relativeTo:))) else { return }
    method_setImplementation(order, imp_implementationWithBlock(nothing))
}()

/// A file dragged from another app over a window. Places count from the top left corner.
@MainActor final class FileDrag: NSObject, @preconcurrency NSDraggingInfo {
    private let window: NSWindow
    private var isInside = false
    /// Not the board of real drags, nor the clipboard. SwiftUI reads it some time after the drop: keep this object as long.
    let draggingPasteboard = NSPasteboard.withUniqueName()
    private(set) var draggingLocation = CGPoint.zero

    convenience init(_ file: String, over window: NSWindow) { self.init([file], over: window) }
    init(_ files: [String], over window: NSWindow) {
        self.window = window
        draggingPasteboard.writeObjects(files.map { URL(filePath: $0) as NSURL })
    }
    isolated deinit { draggingPasteboard.releaseGlobally() }

    /// The innermost view at the place that takes files.
    private var target: NSView? {
        func find(in view: NSView) -> NSView? {
            guard view.convert(view.bounds, to: nil).contains(draggingLocation) else { return nil }
            return view.subviews.reversed().lazy.compactMap(find).first ?? (view.registeredDraggedTypes.isEmpty ? nil : view)
        }
        return window.contentView.flatMap(find)
    }

    func isTaken(at point: CGPoint) -> Bool {
        draggingLocation = CGPoint(x: point.x, y: window.frame.height - point.y)
        return target != nil
    }

    func move(to point: CGPoint, sourceLocation: SourceLocation = #_sourceLocation) throws {
        draggingLocation = CGPoint(x: point.x, y: window.frame.height - point.y)
        let target = try #require(target, "nothing takes files here", sourceLocation: sourceLocation)
        #expect((isInside ? target.draggingUpdated(self) : target.draggingEntered(self)) == .copy, sourceLocation: sourceLocation)
        isInside = true
    }

    func drop(sourceLocation: SourceLocation = #_sourceLocation) {
        #expect(target?.prepareForDragOperation(self) == true, sourceLocation: sourceLocation)
        #expect(target?.performDragOperation(self) == true, sourceLocation: sourceLocation)
        target?.concludeDragOperation(self)
    }

    func leave() { target?.draggingExited(self) }

    var draggingDestinationWindow: NSWindow? { window }
    var draggingSourceOperationMask: NSDragOperation { [.copy, .generic, .link] }
    var draggedImageLocation: CGPoint { draggingLocation }
    var draggedImage: NSImage? { nil }
    var draggingSource: Any? { nil }
    let draggingSequenceNumber = 1
    var draggingFormation = NSDraggingFormation.default
    var animatesToDestination = false
    var numberOfValidItemsForDrop = 1
    let springLoadingHighlight = NSSpringLoadingHighlight.none
    func slideDraggedImage(to screenPoint: CGPoint) {}
    func resetSpringLoading() {}
    func enumerateDraggingItems(
        options: NSDraggingItemEnumerationOptions, for view: NSView?, classes: [AnyClass],
        searchOptions: [NSPasteboard.ReadingOptionKey: Any], using block: (NSDraggingItem, Int, UnsafeMutablePointer<ObjCBool>) -> Void
    ) {}
}
