import CoreBindings
import SwiftUI

extension View {
    /// The alert for a failed call. A window with an open sheet cannot show one, so the sheet does it then.
    func failureAlert(isPresenting: Bool, settings: Bool = false) -> some View {
        modifier(FailureAlert(isPresenting: isPresenting, settings: settings))
    }
}

private struct FailureAlert: ViewModifier {
    @Environment(AppModel.self) private var model
    let isPresenting: Bool
    /// The Settings window shows its own failures, the main window all others, and those as well once Settings is closed.
    let settings: Bool

    private var failure: Failure? {
        guard isPresenting, let failure = model.failure, (failure.subject == .settings && model.isSettingsOpen) == settings else { return nil }
        return failure
    }

    /// macOS gives an alert three buttons at most. It leaves the others out without a word, and the one that closes it is the last.
    private var fitsAnAlert: Bool { failure.map(model.buttons).map { $0.count <= 3 } ?? true }

    func body(content: Content) -> some View {
        let inAlert = fitsAnAlert ? failure : nil
        let inSheet = fitsAnAlert ? nil : failure
        content.sheet(item: Binding(get: { inSheet }, set: { if $0 == nil, inSheet != nil { model.failure = nil } })) {
            FailureSheet(failure: $0)
        }
        .alert(
            inAlert?.message.title ?? "",
            isPresented: Binding(get: { inAlert != nil }, set: { if !$0, inAlert != nil { model.failure = nil } }),
            presenting: inAlert
        ) { failure in
            let buttons = model.buttons(for: failure)
            if buttons.count == 1 {
                // It only confirms that the message was read. As a cancel button it would not take Return.
                Button(Strings.Common.ok) { Task { await model.answer(failure, with: buttons[0].action) } }
            } else {
                ForEach(buttons) { button in
                    Button(button.title, role: button.role) { Task { await model.answer(failure, with: button.action) } }
                }
            }
        } message: { failure in
            Text(failure.message.body)
        }
    }
}

/// The same with room for every answer.
struct FailureSheet: View {
    @Environment(AppModel.self) private var model
    let failure: Failure

    var body: some View {
        let buttons = model.buttons(for: failure)
        let links = buttons.filter { [.copyReport, .showLog].contains($0.action) }
        let answers = buttons.filter { !links.contains($0) }
        SheetLayout {
            VStack(alignment: .leading, spacing: 12) {
                SheetHeader(title: failure.message.title, detail: failure.message.body) { icon }
                HStack(spacing: 14) {
                    ForEach(links) { link in
                        AsyncButton(link.title) {
                            // Beside the log, the question stays.
                            if link.action == .showLog {
                                await model.run(link.action, of: failure.message, about: failure.subject)
                            } else {
                                await model.answer(failure, with: link.action)
                            }
                        }
                        .buttonStyle(.link)
                    }
                }
                .padding(.leading, 80)
            }
        } buttons: {
            // The likeliest is the last, where the eye ends and Return presses it.
            ForEach(answers.reversed()) { answer in
                AsyncButton(answer.title, role: answer.role) { await model.answer(failure, with: answer.action) }
                    .keyboardShortcut(answer.role == .cancel ? .cancelAction : answer == answers.first && answer.role == nil ? .defaultAction : nil)
            }
        }
    }

    @ViewBuilder private var icon: some View {
        if let program { ProgramIcon(source: .file(program.iconPath), size: 64) } else { Image(nsImage: NSApp.applicationIconImage).resizable() }
    }

    /// What it was about, also when that is a file for a program.
    private var program: ProgramView? {
        switch failure.subject {
        case .program(let id): model.program(id)
        case .job(let id): model.job(id)?.program.flatMap(model.program)
        case .engine, .app, .settings: nil
        }
    }
}
