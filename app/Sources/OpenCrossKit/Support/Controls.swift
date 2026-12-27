import CoreBindings
import SwiftUI

/// A button whose action waits for the core. It cannot be pressed again until that is over.
struct AsyncButton<Label: View>: View {
    var role: ButtonRole?
    let action: @MainActor () async -> Void
    @ViewBuilder let label: Label
    @Environment(\.page) private var page
    /// The pages it was pressed on and still works for.
    @State private var working: Set<String> = []

    var body: some View {
        Button(role: role) {
            working.insert(page)
            Task { [page] in
                await action()
                working.remove(page)
            }
        } label: {
            label
        }
        .disabled(working.contains(page))
    }
}

extension EnvironmentValues {
    /// What a view is about that shows one thing after another, for controls in it that remember something.
    @Entry var page = ""
}

extension AsyncButton where Label == Text {
    init(_ title: String, role: ButtonRole? = nil, action: @escaping @MainActor () async -> Void) {
        self.init(role: role, action: action) { Text(title) }
    }
}

/// The frame every sheet shares: content, then buttons at the bottom right.
struct SheetLayout<Content: View, Buttons: View>: View {
    var width: CGFloat = 420
    var help: HelpTopic?
    @ViewBuilder let content: Content
    @ViewBuilder let buttons: Buttons

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            content
            HStack {
                if let help { HelpButton(topic: help) }
                Spacer()
                buttons
            }
        }
        .padding(20)
        .frame(width: width)
        .fixedSize(horizontal: false, vertical: true)
    }
}

/// Closes a sheet with Return and with Escape. A button has one shortcut only, so an invisible one takes the other.
struct ClosingDefaultButton: View {
    let title: String
    let action: @MainActor () -> Void

    var body: some View {
        Button(title, role: .cancel, action: action).keyboardShortcut(.defaultAction)
            .background {
                Button("", action: action).keyboardShortcut(.cancelAction)
                    .opacity(0).allowsHitTesting(false).focusable(false).accessibilityHidden(true)
            }
    }
}

/// A box to tick with a line below that explains it. A click on either ticks it: a second text of a `Toggle` would not.
struct Tick: View {
    @Binding var isOn: Bool
    let title: String
    let detail: String

    var body: some View {
        Toggle(isOn: $isOn) {
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                Text(detail).font(.callout).foregroundStyle(.quiet)
            }
            .contentShape(.rect)
        }
    }
}

extension View {
    /// For a list in a sheet: its last visible row fades while there is more below, because the scroll bar is mostly hidden.
    func fadesWhereItGoesOn() -> some View { modifier(FadeWhereItGoesOn()) }
}

private struct FadeWhereItGoesOn: ViewModifier {
    @State private var goesOn = false

    func body(content: Content) -> some View {
        content
            .onScrollGeometryChange(for: Bool.self) { $0.contentSize.height - $0.visibleRect.maxY > 4 } action: { goesOn = $1 }
            .mask {
                VStack(spacing: 0) {
                    Rectangle()
                    LinearGradient(colors: [.black, .black.opacity(goesOn ? 0.1 : 1)], startPoint: .top, endPoint: .bottom).frame(height: 34)
                }
            }
    }
}

/// A page without a list. Its ground goes on under the title bar: only for something that scrolls macOS leaves out the line and
/// the shade there.
struct StillPage<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        GeometryReader { window in
            ScrollView {
                content.frame(width: window.size.width, height: window.size.height)
            }
            .scrollBounceBehavior(.basedOnSize)
            .scrollEdgeEffectHidden(true, for: .top)
        }
    }
}
