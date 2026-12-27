import CoreBindings
import SwiftUI

/// Runs one Windows command and shows what it printed. Opened from Advanced, and goes back there.
struct CommandSheet: View {
    private enum Stage: Equatable {
        case nothingYet, running
        case ended(output: String)
    }

    @Environment(AppModel.self) private var model
    /// Carries the settings being edited in Advanced.
    let program: ProgramView
    @State private var command = ""
    @State private var stage = Stage.nothingYet
    @FocusState private var isEditing: Bool

    var body: some View {
        SheetLayout(width: 520) {
            ProgramHeader(
                program: program, title: Strings.Program.commandTitle, detail: Strings.Program.commandDetail(program.bottleName))
            TextField(Strings.Program.command, text: $command, prompt: Text(Strings.Program.commandExample))
                .labelsHidden()
                .accessibilityLabel(Strings.Program.command)
                .monospaced()
                .focused($isEditing)
            output
        } buttons: {
            Button(Strings.Common.close, role: .cancel) { model.sheet = .advanced(program) }.keyboardShortcut(.cancelAction)
            AsyncButton(Strings.Program.run) { await run() }
                .keyboardShortcut(.defaultAction)
                .disabled(command.allSatisfy(\.isWhitespace) || stage == .running)
        }
        .defaultFocus($isEditing, true)
    }

    private var output: some View {
        ZStack {
            switch stage {
            case .nothingYet: note(Strings.Program.outputLater)
            case .running:
                HStack(spacing: 8) {
                    ProgressView().controlSize(.small)
                    note(Strings.Program.running)
                }
            case .ended(""): note(Strings.Program.noOutput)
            case .ended(let text): LongText(text: text, label: Strings.Program.output, inset: NSSize(width: 6, height: 8))
            }
        }
        .modifier(TextWell(height: 220))
    }

    private func note(_ text: String) -> some View { Text(text).foregroundStyle(.quiet) }

    private func run() async {
        let before = stage
        stage = .running
        let result = await model.run(command: command, in: program)
        // When it could not run, the alert says why and the last output stays.
        stage = result.map { .ended(output: $0) } ?? before
        if let result { model.desktop.announce(result.isEmpty ? Strings.Program.noOutput : Strings.Program.commandEnded) }
    }
}
