import AppKit
import SwiftUI

/// Read-only text that stays quick with a megabyte in it, which SwiftUI's own does not: `NSTextView` lays out what is visible.
struct LongText: NSViewRepresentable {
    let text: String
    /// What it is, for VoiceOver.
    let label: String
    let inset: NSSize
    /// Fills a window: it can be searched, and takes the keyboard for ⌘F and the arrow keys.
    var isDocument = false

    func makeNSView(context: Context) -> NSScrollView {
        let scroll = NSTextView.scrollableTextView()
        guard let view = scroll.documentView as? NSTextView else { return scroll }
        view.isEditable = false
        view.isRichText = false
        view.usesFindBar = isDocument
        view.isIncrementalSearchingEnabled = isDocument
        view.textContainerInset = inset
        view.font = .monospacedSystemFont(ofSize: NSFont.preferredFont(forTextStyle: .callout).pointSize, weight: .regular)
        view.textColor = .textColor
        view.setAccessibilityLabel(label)
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        guard let view = scroll.documentView as? NSTextView, view.string != text else { return }
        view.string = text
        if isDocument { view.window?.makeFirstResponder(view) }
    }
}
