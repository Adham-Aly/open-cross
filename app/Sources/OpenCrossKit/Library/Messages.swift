import CoreBindings
import SwiftUI

/// What happened to a program or job and what can be done.
struct ProblemText: View {
    @Environment(AppModel.self) private var model
    let message: UiMessage
    let subject: Subject
    /// What is being added because of it.
    var work: JobView?
    /// Off for what goes away by itself.
    var canClose = true
    var tone = Tone.fault

    /// With the last two nothing is known to be wrong.
    enum Tone { case fault, question, note }

    var body: some View {
        let buttons = model.buttons(for: message, about: subject)
        // A report helps where nothing else does. Elsewhere it is a link like the log.
        let hasBetter = message.actions.contains { [.addFile, .stop, .runSetupFiles, .chooseProgram, .useLocalFile, .showInstaller].contains($0) } || tone != .fault
        let links = buttons.filter { $0.action == .showLog || $0.action == .copyReport && hasBetter }
        // Files that are known by name have a place of their own.
        let answers = buttons.filter { !links.contains($0) && $0.action != .dismiss && ($0.action != .addFile || message.missing.isEmpty) }
        WithSymbol(symbol: tone.symbol, colour: tone == .fault ? .orange : .secondary) {
            Text(message.title).bold().fixedSize(horizontal: false, vertical: true).padding(.trailing, 20)
            if !message.body.isEmpty { Text(Format.wrapping(message.body)).fixedSize(horizontal: false, vertical: true) }
            // The file itself is the likeliest answer, before any other.
            if !message.missing.isEmpty, case .program(let id) = subject, let program = model.program(id) {
                MissingFiles(program: program, names: message.missing, isListed: !message.missing.allSatisfy(message.body.contains), work: work)
                    .padding(.top, 4)
            }
            if !answers.isEmpty {
                ViewThatFits(in: .horizontal) {
                    HStack { all(answers) }
                    VStack(alignment: .leading) { all(answers) }
                }
                .padding(.top, 4)
            }
            if !links.isEmpty {
                HStack(spacing: 14) {
                    ForEach(links) { button($0).buttonStyle(.link) }
                    if !message.missing.isEmpty {
                        Spacer(minLength: 0)
                        HelpButton(topic: .missingFile).controlSize(.small)
                    }
                }
            }
        }
        // Laid over it, so that VoiceOver and the Tab key come to it after the answers.
        .overlay(alignment: .topTrailing) {
            if canClose { CloseButton { await model.run(.dismiss, of: message, about: subject) } }
        }
    }

    /// The likeliest answer comes first and stands out, unless a file is asked for above it.
    @ViewBuilder private func all(_ answers: [MessageButton]) -> some View {
        ForEach(answers) { answer in
            if answer == answers.first, message.missing.isEmpty, tone == .fault, answer.action != .removeProgram {
                button(answer).buttonStyle(.borderedProminent)
            } else {
                button(answer)
            }
        }
    }

    private func button(_ button: MessageButton) -> some View {
        AsyncButton(button.title, role: button.role) { await model.run(button.action, of: message, about: subject) }
            .fixedSize()
    }
}

extension ProblemText.Tone {
    fileprivate var symbol: String {
        switch self {
        case .fault: "exclamationmark.triangle.fill"
        case .question: "questionmark.circle"
        case .note: "info.circle"
        }
    }
}

/// Closes a message. On the line of its title.
private struct CloseButton: View {
    let action: @MainActor () async -> Void

    var body: some View {
        AsyncButton(action: action) {
            Label(Strings.LibraryPage.closeMessage, systemImage: "xmark").labelStyle(.iconOnly).imageScale(.small)
        }
        .buttonStyle(.borderless)
        .help(Strings.LibraryPage.closeMessage)
        .padding(.top, 2)
    }
}

/// Where the files go that a program lacks. All of the details take them as well.
private struct MissingFiles: View {
    @Environment(AppModel.self) private var model
    @Environment(\.colorSchemeContrast) private var contrast
    let program: ProgramView
    let names: [String]
    /// The words above name only the first of many.
    let isListed: Bool
    let work: JobView?
    private static let shown = 8

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if isListed {
                VStack(alignment: .leading, spacing: 2) {
                    ForEach(names.prefix(Self.shown), id: \.self) { Text($0).font(.callout.monospaced()).lineLimit(1).truncationMode(.middle) }
                    if names.count > Self.shown {
                        Text(Strings.LibraryPage.moreFiles(names.count - Self.shown)).font(.callout).foregroundStyle(.quiet)
                    }
                }
            }
            VStack(spacing: 6) {
                if let work, work.phase.isActive {
                    JobProgress(job: work, status: model.status(of: work))
                } else {
                    let title = Strings.LibraryPage.addMissing(names.count)
                    AsyncButton(title) { await model.chooseSomething(for: program) }.buttonStyle(.borderedProminent)
                        .accessibilityLabel("\(title) \(names.joined(separator: ", "))")
                    Text(Strings.LibraryPage.dropMissing(names.count)).font(.callout).foregroundStyle(.quiet)
                }
            }
            .padding(12)
            .frame(maxWidth: .infinity, minHeight: 72)
            .background(.tint.opacity(0.06), in: .rect(cornerRadius: 12, style: .continuous))
            .overlay {
                RoundedRectangle(cornerRadius: 12, style: .continuous)
                    .strokeBorder(.tint.opacity(contrast == .increased ? 1 : 0.7), style: StrokeStyle(lineWidth: 1.5, dash: [6, 5]))
            }
        }
    }
}

/// What the core says about a program. An address at its end leads to more.
struct Notice {
    let words: String
    let page: URL?

    init(_ text: String) {
        let address = text.split(separator: " ").last { $0.hasPrefix("https://") }
        page = address.flatMap { text.hasSuffix($0) ? URL(string: String($0)) : nil }
        words = page == nil ? text : text.dropLast(address?.count ?? 0).trimmingCharacters(in: .whitespaces)
    }
}

/// Something worth knowing before or after installing.
struct NoticeText: View {
    let text: String
    /// It says that the program will not work.
    var isWarning = false
    /// For something that is told once.
    var close: (@MainActor () async -> Void)?

    var body: some View {
        WithSymbol(symbol: isWarning ? "exclamationmark.triangle.fill" : "info.circle", colour: isWarning ? .orange : .secondary) {
            let notice = Notice(text)
            Text(Format.wrapping(notice.words)).fixedSize(horizontal: false, vertical: true).padding(.trailing, close == nil ? 0 : 20)
            if let page = notice.page { Link(Strings.Common.learnMore, destination: page).help(page.absoluteString) }
        }
        .overlay(alignment: .topTrailing) { if let close { CloseButton(action: close) } }
    }
}

/// Something that goes on by itself and has no end that could be shown.
struct BusyText: View {
    let title: String
    let detail: String

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            ProgressView().controlSize(.small).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 6) {
                Text(title).bold()
                Text(detail).foregroundStyle(.quiet)
            }
            .fixedSize(horizontal: false, vertical: true)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
    }
}

private struct WithSymbol<Content: View>: View {
    let symbol: String
    let colour: Color
    @ViewBuilder let content: Content

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Image(systemName: symbol).foregroundStyle(colour).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 6) { content }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}
