import SwiftUI

/// The surface of a card: a quiet wash in the icon's own two hues, lighter behind the icon.
struct CardSurface: View {
    @Environment(\.colorScheme) private var scheme
    @Environment(\.colorSchemeContrast) private var contrast
    let palette: Palette
    var corner = CardShape.corner
    /// The middle of the icon, from the top left. Nil: in the middle.
    var light: CGPoint?
    var isRaised = false

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: corner, style: .continuous)
        let isDark = scheme == .dark
        shape
            .fill(LinearGradient(
                colors: isDark
                    ? [palette.colour(\.first, lightness: 0.40, chroma: 0.08), palette.colour(\.second, lightness: 0.275, chroma: 0.058)]
                    : [palette.colour(\.first, lightness: 0.905, chroma: 0.066), palette.colour(\.second, lightness: 0.948, chroma: 0.042)],
                startPoint: .topLeading, endPoint: .bottomTrailing))
            .overlay {
                if contrast != .increased {
                    GeometryReader { card in
                        let light = light ?? CGPoint(x: card.size.width / 2, y: card.size.height * 0.36)
                        shape.fill(RadialGradient(
                            colors: isDark
                                ? [.white.opacity(0.12), .white.opacity(0.05), .white.opacity(0)]
                                : [.white.opacity(0.55), .white.opacity(0.2), .white.opacity(0)],
                            center: UnitPoint(x: light.x / max(card.size.width, 1), y: light.y / max(card.size.height, 1)),
                            startRadius: 0, endRadius: 170))
                    }
                }
            }
            .overlay {
                shape.strokeBorder(
                    contrast == .increased
                        ? AnyShapeStyle(.primary) : AnyShapeStyle(isDark ? .white.opacity(0.09) : .black.opacity(0.055)), lineWidth: 1)
            }
            .compositingGroup()
            .shadow(
                color: .black.opacity(isRaised ? (isDark ? 0.5 : 0.17) : (isDark ? 0.25 : 0.06)), radius: isRaised ? 16 : 5,
                y: isRaised ? 8 : 2)
    }
}

/// Second lines. The system's secondary color is too weak at their size, and more so on a card; this keeps 4.5 to 1 on every hue.
struct QuietText: ShapeStyle {
    func resolve(in environment: EnvironmentValues) -> some ShapeStyle {
        Color.primary.opacity(environment.colorSchemeContrast == .increased ? 1 : environment.colorScheme == .dark ? 0.8 : 0.72)
    }
}

extension ShapeStyle where Self == QuietText {
    static var quiet: QuietText { QuietText() }
}

/// The ground of a button at rest. It has an edge when the system is asked for more contrast.
private struct RestingGround<S: InsettableShape>: View {
    @Environment(\.colorScheme) private var scheme
    @Environment(\.colorSchemeContrast) private var contrast
    let shape: S

    var body: some View {
        shape.fill(.white.opacity(scheme == .dark ? 0.17 : 0.85))
            .shadow(color: .black.opacity(scheme == .dark ? 0 : 0.1), radius: 1, y: 0.5)
            .overlay { if contrast == .increased { shape.strokeBorder(.primary, lineWidth: 1) } }
    }
}

/// The one button of a card. It takes the accent colour when the card is under the pointer or selected.
struct CardButtonStyle: ButtonStyle {
    enum Size {
        case regular, small

        var height: CGFloat { self == .small ? 24 : 30 }
        var width: CGFloat { self == .small ? 48 : 62 }
        var inset: CGFloat { self == .small ? 11 : 15 }
        var font: Font { self == .small ? .callout : .body }
    }

    @Environment(\.isEnabled) private var isEnabled
    var isProminent = false
    var size = Size.regular

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(size.font.weight(.semibold)).lineLimit(1).fixedSize()
            .foregroundStyle(isProminent ? AnyShapeStyle(.white) : AnyShapeStyle(.primary))
            .padding(.horizontal, size.inset)
            .frame(minWidth: size.width).frame(height: size.height)
            .background {
                if isProminent { Capsule().fill(.tint) } else { RestingGround(shape: Capsule(style: .circular)) }
            }
            .brightness(configuration.isPressed ? -0.08 : 0)
            .scaleEffect(configuration.isPressed ? 0.97 : 1)
            .opacity(isEnabled ? 1 : 0.5)
            .contentShape(.capsule)
    }
}

/// Small round buttons: Stop and More.
struct RoundButtonStyle: ButtonStyle {
    @Environment(\.isEnabled) private var isEnabled
    let size: CGFloat

    func makeBody(configuration: Configuration) -> some View {
        configuration.label.labelStyle(.iconOnly).font(.system(size: size * 0.38, weight: .semibold)).foregroundStyle(.primary.opacity(0.8))
            .frame(width: size, height: size)
            .background { RestingGround(shape: Circle()) }
            .brightness(configuration.isPressed ? -0.08 : 0)
            .opacity(isEnabled ? 1 : 0.5)
            .contentShape(.circle)
    }
}
