import AppKit
import SwiftUI

/// Draws one demo state in a window that is never on the screen, writes the picture or checks its accessibility, and exits.
@MainActor enum OffscreenRun {
    struct Failed: Error, CustomStringConvertible { let description: String }

    static func start(_ state: DemoState, options: LaunchOptions) -> Never {
        let app = OffscreenApplication.shared
        // No Dock icon, no menu bar, and the user's window keeps the focus.
        app.setActivationPolicy(.prohibited)
        if options.accessibility { AccessibilityTree.prepare() }
        if options.textSize == .largest {
            FileHandle.standardError.write(Data("note: macOS draws text styles at one size; only views that read it react\n".utf8))
        }
        Task {
            do {
                let window = await window(for: state, options: options)
                if let file = options.snapshot { try write(window, isFramed: options.isFramed, to: file) }
                if options.accessibility { try AccessibilityTree(window).check() }
                exit(0)
            } catch {
                FileHandle.standardError.write(Data("\(state.name): \(error)\n".utf8))
                exit(1)
            }
        }
        // Otherwise AppKit logs the exception and the run waits for a result that never comes.
        UserDefaults.standard.register(defaults: ["NSApplicationCrashOnExceptions": true])
        // A picture takes a second. A script that waits for one must not wait for ever.
        DispatchQueue.global().asyncAfter(deadline: .now() + 30) {
            FileHandle.standardError.write(Data("\(state.name): took too long\n".utf8))
            exit(1)
        }
        app.run()
        exit(0)
    }

    private static func window(for state: DemoState, options: LaunchOptions) async -> NSWindow {
        let model = state.makeModel()
        await model.start()
        state.prepare(model)
        let isMainWindow = state.surface == .window && model.sheet == nil
        // A sheet has no title bar.
        let style: NSWindow.StyleMask =
            model.sheet == nil && state.surface != .removal ? [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView] : .borderless
        let window = OffscreenWindow(contentRect: .zero, styleMask: style, backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.appearance = NSAppearance(named: options.appearance == .dark ? .darkAqua : .aqua)
        // The text of a search field goes by that of the app.
        NSApp.appearance = window.appearance

        let content = content(of: state, model: model)
        var capture = state.style
        capture.increasedContrast = options.increasedContrast
        let host = NSHostingView(rootView: content
            .background(Color(nsColor: .windowBackgroundColor))
            .environment(model)
            .environment(state.makeUpdates(for: model))
            .captured(as: capture)
            .dynamicTypeSize(options.textSize == .largest ? .accessibility5 : .large))
        if isMainWindow {
            host.sceneBridgingOptions = [.title, .toolbars]
            // The size first, as in the app: the page scrolls to the selection as soon as it has one.
            let size = options.size ?? CGSize(width: 860, height: 600)
            window.setContentSize(size)
            host.frame.size = size
            window.contentView = host
            window.setContentSize(size)
        } else {
            window.contentView = host
            window.setContentSize(options.size ?? host.fittingSize)
        }
        window.becomeMain()
        window.becomeKey()
        // Lists, toolbars and symbols appear over a few turns of the run loop.
        var turns = 0
        while turns < 10 || IconLoader.pending > 0 {
            turns += 1
            window.layoutIfNeeded()
            // A sheet grows with what it finds out.
            if !isMainWindow, options.size == nil { window.setContentSize(host.fittingSize) }
            if let content = window.contentView { removeGlass(in: content) }
            window.displayIfNeeded()
            try? await Task.sleep(for: .milliseconds(30))
        }
        return window
    }

    /// Colours on glass are mixed with what lies behind on the screen only. Captured, they are black or missing.
    static func removeGlass(in view: NSView) {
        if let glass = view as? NSGlassEffectView, let content = glass.contentView, let parent = glass.superview {
            glass.contentView = nil
            content.frame = glass.frame
            content.translatesAutoresizingMaskIntoConstraints = true
            content.autoresizingMask = [.width, .height]
            parent.addSubview(content)
            removeEdges(in: content)
        }
        view.subviews.forEach(removeGlass)
    }

    /// On glass what scrolls fades out below the title bar. Without it macOS draws a line there, which the app never shows.
    private static func removeEdges(in view: NSView) {
        if "\(type(of: view))" == "NSScrollPocket" { view.isHidden = true }
        view.subviews.forEach(removeEdges)
    }

    @ViewBuilder private static func content(of state: DemoState, model: AppModel) -> some View {
        switch state.surface {
        case .settings: SettingsPane()
        case .removal: if let removal = model.removal { RemovalSheet(removal: removal) }
        case .help: HelpPage()
        case .topic(let topic): HelpText(topic: topic)
        case .acknowledgements: AcknowledgementsPage()
        case .update(let stage): UpdatePage(stage: stage) { _ in }
        case .window:
            if let sheet = model.sheet { SheetContent(sheet: sheet) } else { RootView() }
        }
    }

    private static func write(_ window: NSWindow, isFramed: Bool, to file: String) throws {
        // The view around the content also holds the title bar and toolbar.
        guard let view = window.contentView?.superview ?? window.contentView, let bitmap = bitmap(view.bounds.size) else {
            throw Failed(description: "nothing to draw")
        }
        view.cacheDisplay(in: view.bounds, to: bitmap)
        let picture = isFramed ? try framed(bitmap) : bitmap
        guard let png = picture.representation(using: .png, properties: [:]) else { throw Failed(description: "no PNG") }
        try png.write(to: URL(filePath: file), options: .atomic)
    }

    /// For a Retina display.
    private static func bitmap(_ size: CGSize) -> NSBitmapImageRep? {
        let bitmap = NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: Int(size.width * 2), pixelsHigh: Int(size.height * 2), bitsPerSample: 8, samplesPerPixel: 4,
            hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)
        bitmap?.size = size
        return bitmap
    }

    /// The window as it stands on a desktop, with its round corners and shadow and nothing behind it.
    private static func framed(_ window: NSBitmapImageRep) throws -> NSBitmapImageRep {
        let margin = 40.0, drop = 12.0, corner = 26.0, size = window.size
        guard let canvas = bitmap(CGSize(width: size.width + 2 * margin, height: size.height + 2 * margin)) else {
            throw Failed(description: "nothing to draw on")
        }
        let place = CGRect(origin: CGPoint(x: margin, y: margin + drop / 2), size: size)
        let shape = NSBezierPath(cgPath: Path(roundedRect: place, cornerRadius: corner, style: .continuous).cgPath)
        NSGraphicsContext.saveGraphicsState()
        defer { NSGraphicsContext.restoreGraphicsState() }
        NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: canvas)
        NSGraphicsContext.saveGraphicsState()
        let shadow = NSShadow()
        shadow.shadowColor = .black.withAlphaComponent(0.35)
        shadow.shadowBlurRadius = 30
        shadow.shadowOffset = CGSize(width: 0, height: -drop)
        shadow.set()
        NSColor.black.setFill()
        shape.fill()
        NSGraphicsContext.restoreGraphicsState()
        NSGraphicsContext.saveGraphicsState()
        shape.addClip()
        window.draw(in: place, from: .zero, operation: .copy, fraction: 1, respectFlipped: false, hints: nil)
        NSGraphicsContext.restoreGraphicsState()
        // The fine edge that macOS draws around every window.
        NSColor.gray.withAlphaComponent(0.45).setStroke()
        shape.lineWidth = 0.5
        shape.stroke()
        NSGraphicsContext.current?.flushGraphics()
        return canvas
    }
}

private final class OffscreenApplication: NSApplication {
    override var isActive: Bool { true }
}

/// Draws as the front window does, although it never is.
private final class OffscreenWindow: NSWindow {
    override var isKeyWindow: Bool { true }
    override var isMainWindow: Bool { true }
    /// Otherwise its title and buttons are grey.
    override var isVisible: Bool { true }
}
