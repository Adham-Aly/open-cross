import AppKit
import SwiftUI

/// How far a job is, around the sign for stopping it. Without a fraction a part of the ring goes round slowly.
struct ProgressRing: View {
    let fraction: Double?
    /// A job that waits for its turn shows an empty ring.
    var isStarted = true
    var hasStop = true

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.colorSchemeContrast) private var contrast
    @Environment(\.colorScheme) private var scheme

    static let size: CGFloat = 30
    private static let line: CGFloat = 3

    var body: some View {
        // The accent color disappears on a dark card.
        let isDark = scheme == .dark
        let style = isDark ? AnyShapeStyle(.white) : AnyShapeStyle(.tint)
        ZStack {
            Circle().stroke(.primary.opacity(contrast == .increased ? 0.4 : isDark ? 0.25 : 0.16), lineWidth: Self.line)
            if isStarted {
                Group {
                    if let fraction { known(fraction, style) } else { TurningArc(line: Self.line, color: isDark ? .white : .controlAccentColor) }
                }
                .transition(.opacity)
            }
            if hasStop { RoundedRectangle(cornerRadius: 2).fill(style).frame(width: 9, height: 9) }
        }
        .padding(Self.line / 2)
        .frame(width: Self.size, height: Self.size)
        .contentShape(.circle)
        .animation(.easeInOut(duration: 0.25), value: fraction == nil)
        .accessibilityHidden(true)
    }

    private func known(_ fraction: Double, _ style: AnyShapeStyle) -> some View {
        Circle().trim(from: 0, to: min(max(fraction, 0.02), 1))
            .stroke(style, style: StrokeStyle(lineWidth: Self.line, lineCap: .round))
            .rotationEffect(.degrees(-90))
            .animation(reduceMotion ? nil : .smooth(duration: 0.6), value: fraction)
    }
}

/// Something is on its way and nobody knows how far: the one sign for that on cards.
struct BusySign: View {
    @Environment(\.colorScheme) private var scheme
    @Environment(\.colorSchemeContrast) private var contrast

    var body: some View {
        TurningArc(line: 2.5, color: .labelColor, opacity: scheme == .dark ? 0.8 : 0.72)
            .background { Circle().stroke(.primary.opacity(contrast == .increased ? 0.5 : scheme == .dark ? 0.25 : 0.16), lineWidth: 2.5) }
            .padding(1.25).frame(width: 18, height: 18).accessibilityHidden(true)
    }
}

/// A quarter of the ring that goes round, or the whole one fading in and out. Core Animation moves it by itself: an
/// installation can take an hour, and SwiftUI would draw every frame of it on the main thread.
private struct TurningArc: NSViewRepresentable {
    @Environment(\.accessibilityReduceMotion) private var standsStill
    let line: CGFloat
    let color: NSColor
    var opacity: CGFloat = 1

    func makeNSView(context: Context) -> ArcView { ArcView(line: line) }
    func updateNSView(_ view: ArcView, context: Context) {
        view.standsStill = standsStill
        (view.color, view.opacity) = (color, opacity)
        view.needsDisplay = true
    }

    final class ArcView: NSView {
        private let arc = CAShapeLayer()
        var color = NSColor.labelColor
        var opacity: CGFloat = 1
        var standsStill = false { didSet { if standsStill != oldValue { move() } } }

        init(line: CGFloat) {
            super.init(frame: .zero)
            wantsLayer = true
            arc.fillColor = nil
            arc.lineWidth = line
            arc.lineCap = .round
            layer?.addSublayer(arc)
        }
        required init?(coder: NSCoder) { nil }

        override func layout() {
            super.layout()
            arc.frame = bounds
            arc.path = CGPath(ellipseIn: bounds, transform: nil)
        }

        override var wantsUpdateLayer: Bool { true }
        override func updateLayer() { arc.strokeColor = color.withAlphaComponent(opacity).cgColor }

        // A layer loses its animations with its window.
        override func viewDidMoveToWindow() { move() }

        private func move() {
            arc.removeAllAnimations()
            // A standing part would read as a quarter done.
            arc.strokeEnd = standsStill ? 1 : 0.25
            let animation = CABasicAnimation(keyPath: standsStill ? "opacity" : "transform.rotation.z")
            animation.fromValue = standsStill ? 0.75 : 0
            animation.toValue = standsStill ? 0.25 : -2 * Double.pi
            animation.duration = standsStill ? 1.6 : 1.8
            animation.autoreverses = standsStill
            animation.repeatCount = .infinity
            arc.add(animation, forKey: "moving")
        }
    }
}
