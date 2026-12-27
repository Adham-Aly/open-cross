import SwiftUI

/// What a round help button explains. The words are in `Strings.Help`.
enum HelpTopic: CaseIterable {
    case wholeFolder, missingFile, graphics, graphicsOfOlderEngine, fix, undo, delete, steamGames, setupFiles, window
}

/// macOS's own round button with a question mark. A small window beside it says a few sentences.
struct HelpButton: View {
    let topic: HelpTopic
    /// What applies to this program now, said first.
    var now: String?
    @State private var isOpen = false

    var body: some View {
        HelpLink { isOpen = true }
            .accessibilityLabel(Strings.Help.title(of: topic))
            .popover(isPresented: $isOpen, arrowEdge: .bottom) { HelpText(topic: topic, now: now) }
    }
}

struct HelpText: View {
    let topic: HelpTopic
    var now: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(Strings.Help.title(of: topic)).font(.headline).accessibilityAddTraits(.isHeader)
            if let now { Text(now) }
            Text(Format.wrapping(Strings.Help.text(of: topic)))
        }
        // It would look like the row of a form that its button is in.
        .font(.body).foregroundStyle(Color.primary).multilineTextAlignment(.leading).textCase(nil)
        .fixedSize(horizontal: false, vertical: true)
        .frame(width: 300, alignment: .leading)
        .padding(16)
    }
}
