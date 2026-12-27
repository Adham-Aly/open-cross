import AppKit
import Observation

/// Draws the progress of running jobs over the Dock icon.
@MainActor final class DockProgress {
    enum State: Equatable {
        case none
        /// Something is going on, but nobody knows how long it takes.
        case unknown
        /// In hundredths, so that a small step does not draw the icon again.
        case percent(Int)

        @MainActor init(_ model: AppModel) {
            if model.awaitedJobs.isEmpty {
                self = .none
            } else if let fraction = model.overallProgress {
                self = .percent(Int((min(max(fraction, 0), 1) * 100).rounded(.down)))
            } else {
                self = .unknown
            }
        }
    }

    private var following: Task<Void, Never>?

    func follow(_ model: AppModel) {
        following = Task {
            var shown = State.none
            for await state in Observations({ State(model) }) where state != shown {
                shown = state
                show(state)
            }
        }
    }

    private func show(_ state: State) {
        let tile = NSApp.dockTile
        tile.contentView = state == .none ? nil : DockTileView(icon: NSApp.applicationIconImage, state: state)
        tile.display()
    }
}

/// The icon with a bar near its lower edge.
final class DockTileView: NSView {
    private let icon: NSImage
    private let state: DockProgress.State

    init(icon: NSImage, state: DockProgress.State) {
        self.icon = icon
        self.state = state
        super.init(frame: NSRect(x: 0, y: 0, width: 128, height: 128))
    }

    @available(*, unavailable) required init?(coder: NSCoder) { nil }

    override func draw(_ dirtyRect: NSRect) {
        icon.draw(in: bounds)
        let unit = bounds.width / 128
        let track = NSRect(x: 20 * unit, y: 20 * unit, width: 88 * unit, height: 11 * unit)
        let outline = NSBezierPath(roundedRect: track, xRadius: track.height / 2, yRadius: track.height / 2)
        NSColor.black.withAlphaComponent(0.55).setFill()
        outline.fill()

        NSGraphicsContext.saveGraphicsState()
        let inner = track.insetBy(dx: 1.5 * unit, dy: 1.5 * unit)
        NSBezierPath(roundedRect: inner, xRadius: inner.height / 2, yRadius: inner.height / 2).addClip()
        NSColor.white.setFill()
        switch state {
        case .none: break
        case .percent(let percent): fill(inner, to: percent)
        case .unknown: stripes(in: inner, unit: unit)
        }
        NSGraphicsContext.restoreGraphicsState()
    }

    private func fill(_ inner: NSRect, to percent: Int) {
        guard percent > 0 else { return }
        // Never thinner than a dot, or the start would look like nothing.
        let width = inner.height + (inner.width - inner.height) * CGFloat(percent) / 100
        let bar = NSRect(x: inner.minX, y: inner.minY, width: width, height: inner.height)
        NSBezierPath(roundedRect: bar, xRadius: bar.height / 2, yRadius: bar.height / 2).fill()
    }

    private func stripes(in inner: NSRect, unit: CGFloat) {
        let path = NSBezierPath()
        for x in stride(from: inner.minX - inner.height, to: inner.maxX, by: 12 * unit) {
            path.move(to: NSPoint(x: x, y: inner.minY))
            path.line(to: NSPoint(x: x + inner.height, y: inner.maxY))
            path.line(to: NSPoint(x: x + inner.height + 6 * unit, y: inner.maxY))
            path.line(to: NSPoint(x: x + 6 * unit, y: inner.minY))
            path.close()
        }
        path.fill()
    }
}
