import SwiftUI

/// Set while a picture is drawn off screen. Nil in the app itself.
struct CaptureStyle: Equatable {
    var increasedContrast = false
    /// The program or job under the pointer.
    var hovered: String?
    var dropped: DropAction?
    var isInFront = true
}

extension EnvironmentValues {
    @Entry var captureStyle: CaptureStyle?
}

extension View {
    /// For what scrolls beside or in a split view: it starts over with the system's contrast, so pictures set theirs again.
    func capturable() -> some View { modifier(Capturable()) }

    func captured(as style: CaptureStyle) -> some View {
        environment(\.captureStyle, style)
            .environment(\._colorSchemeContrast, style.increasedContrast ? .increased : .standard)
            .environment(\.appearsActive, style.isInFront)
            // A picture shows how things end up, not how they get there.
            .transaction { $0.disablesAnimations = true }
    }
}

private struct Capturable: ViewModifier {
    @Environment(\.captureStyle) private var style

    func body(content: Content) -> some View {
        if let style {
            content.captured(as: style)
        } else {
            content
        }
    }
}

/// The one coloured control in the toolbar.
struct ProminentInToolbar: ViewModifier {
    @Environment(\.captureStyle) private var style
    let hasTitle: Bool

    func body(content: Content) -> some View {
        if style == nil {
            labelled(content).buttonStyle(.glassProminent)
        } else {
            // Coloured glass cannot be drawn off the screen. In pictures a capsule of the same size stands for it.
            labelled(content).fontWeight(.medium).foregroundStyle(.white).buttonStyle(.plain)
                .padding(.horizontal, hasTitle ? 14 : 10).frame(height: 36).background(.tint, in: .capsule)
        }
    }

    @ViewBuilder private func labelled(_ content: Content) -> some View {
        if hasTitle { content.labelStyle(.titleAndIcon) } else { content.labelStyle(.iconOnly) }
    }
}
