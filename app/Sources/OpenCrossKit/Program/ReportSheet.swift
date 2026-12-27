import SwiftUI

/// The text that `Copy Report` puts on the clipboard, shown before it goes there.
struct ReportSheet: View {
    @Environment(AppModel.self) private var model
    let report: AppModel.Report

    var body: some View {
        SheetLayout(width: 560) {
            VStack(alignment: .leading, spacing: 4) {
                Text(Strings.Report.title(report.name)).font(.headline).lineLimit(2).truncationMode(.middle)
                    .accessibilityAddTraits(.isHeader)
                Text(Strings.Report.detail).foregroundStyle(.quiet).fixedSize(horizontal: false, vertical: true)
            }
            LongText(text: report.text, label: Strings.Report.label, inset: NSSize(width: 6, height: 8)).modifier(TextWell(height: 300))
        } buttons: {
            Button(Strings.Common.cancel, role: .cancel) { model.sheet = report.back }.keyboardShortcut(.cancelAction)
            Button(Strings.Report.copy) { model.copy(report) }.keyboardShortcut(.defaultAction)
        }
    }
}

/// Where a sheet shows text of any length, with the edge of a text field.
struct TextWell: ViewModifier {
    let height: CGFloat

    func body(content: Content) -> some View {
        content
            .frame(maxWidth: .infinity)
            .frame(height: height)
            .background(Color(nsColor: .textBackgroundColor))
            .clipShape(.rect(cornerRadius: 6))
            .overlay { RoundedRectangle(cornerRadius: 6).strokeBorder(.separator) }
    }
}
