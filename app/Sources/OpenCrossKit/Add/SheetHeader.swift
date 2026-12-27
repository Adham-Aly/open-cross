import AppKit
import SwiftUI
import UniformTypeIdentifiers

/// Icon, question and one line about it. The same place in every sheet, so that "Checking…" turns into its result quietly.
struct SheetHeader<Icon: View>: View {
    let title: String
    var detail: String?
    var isBusy = false
    @ViewBuilder let icon: Icon

    var body: some View {
        HStack(spacing: 16) {
            icon.frame(width: 64, height: 64).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 8) {
                    // A name can be a whole sentence.
                    Text(title).font(.headline).lineLimit(4).truncationMode(.middle).accessibilityAddTraits(.isHeader)
                    if isBusy { ProgressView().controlSize(.small).accessibilityHidden(true) }
                }
                // Often a sentence, of which nothing may be missing.
                if let detail { Text(Format.wrapping(detail)).foregroundStyle(.quiet) }
            }
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}

/// The plain icon of macOS for its kind. Finder's could be that of another app, which opens such files.
struct FileIcon: View {
    let file: String

    var body: some View {
        Image(nsImage: NSWorkspace.shared.icon(for: kind)).resizable().interpolation(.high).scaledToFit()
    }

    private var kind: UTType {
        var isFolder: ObjCBool = false
        if FileManager.default.fileExists(atPath: file, isDirectory: &isFolder), isFolder.boolValue { return .folder }
        return UTType(filenameExtension: URL(filePath: file).pathExtension)?.conforms(to: .diskImage) == true ? .diskImage : .data
    }
}
