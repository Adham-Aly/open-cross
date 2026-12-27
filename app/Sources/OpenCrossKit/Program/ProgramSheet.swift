import CoreBindings
import SwiftUI

/// The frame of the sheets that ask one thing about a program: its icon beside the question.
struct ProgramSheet<Content: View, Buttons: View>: View {
    let program: ProgramView
    let title: String
    var width: CGFloat = 420
    var help: HelpTopic?
    @ViewBuilder let content: Content
    @ViewBuilder let buttons: Buttons

    var body: some View {
        SheetLayout(width: width, help: help) {
            HStack(alignment: .top, spacing: 16) {
                ProgramIcon(source: .file(program.iconPath), size: 64)
                VStack(alignment: .leading, spacing: 12) {
                    // A name can be a whole sentence.
                    Text(title).font(.headline).lineLimit(4).truncationMode(.middle).accessibilityAddTraits(.isHeader)
                    content
                }
                // Text grows downwards, never out of the sheet.
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        } buttons: {
            buttons
        }
    }
}

/// The top of the sheets that hold more than a question.
struct ProgramHeader: View {
    let program: ProgramView
    let title: String
    let detail: String

    var body: some View {
        HStack(spacing: 12) {
            ProgramIcon(source: .file(program.iconPath), size: 40)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.headline).accessibilityAddTraits(.isHeader)
                Text(detail).foregroundStyle(.quiet).lineLimit(1).truncationMode(.middle).help(detail)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// A sentence that must not be missed, with a symbol beside the colour.
struct Caution: View {
    let text: String

    var body: some View {
        Label {
            Text(text).fixedSize(horizontal: false, vertical: true)
        } icon: {
            Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange).accessibilityHidden(true)
        }
        .font(.callout)
    }
}

/// For actions whose result is not on the screen: the button itself says for a moment that it is done.
struct ConfirmingButton: View {
    @Environment(AppModel.self) private var model
    let title: String
    let done: String
    let fillsWidth: Bool
    /// Whether it was done. A failed call has put up its alert.
    let action: @MainActor () async -> Bool
    @State private var isDone = false

    init(_ title: String, done: String, fillsWidth: Bool = false, action: @escaping @MainActor () async -> Bool) {
        self.title = title
        self.done = done
        self.fillsWidth = fillsWidth
        self.action = action
    }

    var body: some View {
        AsyncButton {
            guard await action() else { return }
            isDone = true
            model.desktop.announce(done)
            try? await Task.sleep(for: .seconds(2))
            isDone = false
        } label: {
            // Both take part in the size, so that nothing around the button moves.
            ZStack {
                Text(title).opacity(isDone ? 0 : 1)
                Label(done, systemImage: "checkmark").opacity(isDone ? 1 : 0)
            }
            .frame(maxWidth: fillsWidth ? .infinity : nil)
        }
        .accessibilityLabel(isDone ? done : title)
    }
}
