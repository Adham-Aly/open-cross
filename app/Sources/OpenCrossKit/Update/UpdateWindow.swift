import AppKit
import SwiftUI

/// One small window for everything an update has to say.
@MainActor final class UpdateWindow: NSObject, NSWindowDelegate {
    private unowned let updates: Updates
    private let window: NSWindow

    init(_ updates: Updates) {
        self.updates = updates
        let content = NSHostingController(rootView: UpdateContent(updates: updates))
        content.sizingOptions = .preferredContentSize
        window = NSWindow(contentViewController: content)
        window.styleMask = [.titled, .closable]
        window.title = Strings.Update.window
        window.isReleasedWhenClosed = false
        window.isRestorable = false
        super.init()
        window.delegate = self
    }

    var isShown: Bool { window.isVisible }

    func show() {
        if !window.isVisible { window.center() }
        window.makeKeyAndOrderFront(nil)
    }

    func close() { window.close() }

    /// Help, About or an alert. The model knows about everything else.
    static var isAnotherOpen: Bool {
        NSApp.modalWindow != nil
            || NSApp.windows.contains { window in
                let isPage = [WindowID.help, WindowID.acknowledgements].contains(window.identifier?.rawValue)
                return window.isVisible && (isPage || window is NSPanel && window.styleMask.isSuperset(of: [.titled, .closable]))
            }
    }

    func windowWillClose(_ notification: Notification) { updates.dismissed() }
}

private struct UpdateContent: View {
    let updates: Updates

    var body: some View {
        UpdatePage(stage: updates.stage) { answer in
            switch answer {
            case .install(let release): updates.install(release)
            case .again: updates.check()
            case .callOff: updates.callOff()
            case .close: updates.close()
            }
        }
    }
}

struct UpdatePage: View {
    enum Answer { case install(Release), again, callOff, close }

    let stage: Updates.Stage
    let answer: @MainActor (Answer) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack(alignment: .top, spacing: 16) {
                Image(nsImage: NSApplication.shared.applicationIconImage).resizable().frame(width: 64, height: 64).accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 6) {
                    Text(title).font(.headline).accessibilityAddTraits(.isHeader)
                    if let detail { Text(detail).foregroundStyle(.quiet) }
                    if isWorking { ProgressBar(fraction: fraction, label: title).padding(.top, 4) }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            if case .offered(let release) = stage, !release.notes.isEmpty { Notes(text: release.notes) }
            HStack { buttons }
        }
        .padding(20)
        .frame(width: 460)
        .fixedSize(horizontal: false, vertical: true)
    }

    private var title: String {
        switch stage {
        case .looking: Strings.Update.looking
        case .upToDate: Strings.Update.upToDate
        case .offered(let release): Strings.Update.offered(release.version)
        case .downloading: Strings.Update.downloading
        case .checking: Strings.Update.checking
        case .waiting: Strings.Update.waitsTitle
        case .failed(let fault): fault.title
        }
    }

    private var detail: String? {
        switch stage {
        case .looking, .downloading, .checking: nil
        case .upToDate: Strings.Update.upToDateDetail
        case .offered: Strings.Update.offeredDetail
        case .waiting(let names): Strings.Update.waitsDetail(names)
        case .failed(let fault): fault.detail
        }
    }

    private var isWorking: Bool {
        switch stage {
        case .looking, .downloading, .checking: true
        case .upToDate, .offered, .waiting, .failed: false
        }
    }

    private var fraction: Double? {
        if case .downloading(let part) = stage { part } else { nil }
    }

    @ViewBuilder private var buttons: some View {
        switch stage {
        case .looking, .downloading, .checking:
            Spacer()
            Button(Strings.Common.cancel, role: .cancel) { answer(.callOff) }.keyboardShortcut(.cancelAction)
        case .upToDate:
            Spacer()
            ClosingDefaultButton(title: Strings.Common.ok) { answer(.close) }
        case .offered(let release):
            Spacer()
            Button(Strings.Update.later, role: .cancel) { answer(.close) }.keyboardShortcut(.cancelAction)
            Button(Strings.Update.install) { answer(.install(release)) }.keyboardShortcut(.defaultAction)
        case .waiting:
            Spacer()
            Button(Strings.Update.callOff) { answer(.callOff) }
            ClosingDefaultButton(title: Strings.Common.ok) { answer(.close) }
        case .failed(let fault):
            Spacer()
            if fault.canTryAgain {
                Button(Strings.Common.cancel, role: .cancel) { answer(.close) }.keyboardShortcut(.cancelAction)
                Button(Strings.title(of: .retry)) { answer(.again) }.keyboardShortcut(.defaultAction)
            } else {
                ClosingDefaultButton(title: Strings.Common.ok) { answer(.close) }
            }
        }
    }
}

/// What is new, as the page of the release says it.
struct Notes: View {
    let text: String
    @State private var height: CGFloat = 0

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 8) {
                ForEach(Array(Self.lines(text).enumerated()), id: \.offset) { _, line in
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        if line.isItem { Text(verbatim: "•").accessibilityHidden(true) }
                        Text(line.words)
                    }
                }
            }
            .textSelection(.enabled)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(12)
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height = $0 }
            .capturable()
        }
        .scrollBounceBehavior(.basedOnSize)
        .frame(height: min(height, 240))
        .background(.quaternary.opacity(0.5), in: .rect(cornerRadius: 10))
    }

    struct Line {
        let words: AttributedString
        /// Of a list.
        let isItem: Bool
    }

    /// Bold text and links are shown as such, headings as bold text.
    static func lines(_ text: String) -> [Line] {
        text.split(whereSeparator: \.isNewline).map { line in
            let line = line.trimmingCharacters(in: .whitespaces), item = line.trimmingPrefix(#/[-*] /#)
            let words = item.replacing(/^#+ (.*)$/) { "**\($0.1)**" }
            let shown = try? AttributedString(markdown: String(words), options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace))
            return Line(words: shown ?? AttributedString(words), isItem: item.count < line.count)
        }
    }
}
