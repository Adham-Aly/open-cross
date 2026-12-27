import SwiftUI

/// Help, How It Works.
struct HelpPage: View {
    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            ForEach(Strings.Shell.help, id: \.title) { part in
                HStack(alignment: .top, spacing: 14) {
                    Image(systemName: part.symbol).font(.title2).foregroundStyle(.tint)
                        .frame(width: 32).accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 4) {
                        Text(part.title).font(.headline).accessibilityAddTraits(.isHeader)
                        Text(part.text).foregroundStyle(.quiet)
                    }
                    .fixedSize(horizontal: false, vertical: true)
                }
                .accessibilityElement(children: .contain)
            }
        }
        .padding(EdgeInsets(top: 20, leading: 24, bottom: 28, trailing: 28))
        .frame(width: 520, alignment: .leading)
        .fixedSize(horizontal: false, vertical: true)
    }
}

/// The licence texts that the app bundle carries.
struct AcknowledgementsPage: View {
    @State private var text: String?

    var body: some View {
        LongText(text: text ?? "", label: Strings.Shell.acknowledgements, inset: NSSize(width: 16, height: 16), isDocument: true)
            .overlay { if text == nil { ProgressView().accessibilityLabel(Strings.Shell.acknowledgements) } }
            .frame(minWidth: 480, minHeight: 320)
            .task { text = await Self.load() }
    }

    @concurrent private static func load() async -> String {
        guard let file = Bundle.main.url(forResource: "Acknowledgements", withExtension: "txt"),
            let text = try? String(contentsOf: file, encoding: .utf8)
        else { return Strings.Shell.noAcknowledgements }
        return text
    }
}
