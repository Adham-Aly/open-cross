import CoreBindings
import SwiftUI

struct UndoSheet: View {
    @Environment(AppModel.self) private var model
    let program: ProgramView

    var body: some View {
        ProgramSheet(program: program, title: Strings.Program.undoTitle(program.name), help: .undo) {
            Text(Strings.Program.undoDetail(program.name))
            ClosedFirst(program: program)
        } buttons: {
            ClosingDefaultButton(title: Strings.Common.cancel) { model.sheet = nil }
            AsyncButton(Strings.Program.undo, role: .destructive) { await model.undoInstall(of: program) }
        }
    }
}

/// Takes back what was added to a program later.
struct RemoveAdditionsSheet: View {
    @Environment(AppModel.self) private var model
    let program: ProgramView
    @State private var kept: Set<AdditionView.ID> = []

    var body: some View {
        let chosen = program.additions.map(\.id).filter { !kept.contains($0) }
        ProgramSheet(program: program, title: Strings.Program.removeAddedTitle(program.name)) {
            VStack(alignment: .leading, spacing: 8) {
                ForEach(program.additions) { addition in
                    let detail = Strings.Program.added(files: addition.files, on: Format.day(addition.added, now: model.today))
                    if program.additions.count > 1 {
                        Tick(isOn: isChosen(addition), title: addition.title, detail: detail)
                    } else {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(addition.title)
                            Text(detail).font(.callout).foregroundStyle(.quiet)
                        }
                    }
                }
            }
            Text(Strings.Program.removeAddedDetail)
            ClosedFirst(program: program)
        } buttons: {
            ClosingDefaultButton(title: Strings.Common.cancel) { model.sheet = nil }
            AsyncButton(Strings.Common.remove, role: .destructive) { await model.removeAdditions(chosen, from: program) }.disabled(chosen.isEmpty)
        }
    }

    private func isChosen(_ addition: AdditionView) -> Binding<Bool> {
        Binding(get: { !kept.contains(addition.id) }, set: { if $0 { kept.remove(addition.id) } else { kept.insert(addition.id) } })
    }
}

struct RenameSheet: View {
    @Environment(AppModel.self) private var model
    let program: ProgramView
    @State private var name: String
    @FocusState private var isEditing: Bool

    init(program: ProgramView) {
        self.program = program
        _name = State(initialValue: program.name)
    }

    var body: some View {
        let refusal = ProgramName.refusal(of: name)
        ProgramSheet(program: program, title: Strings.Program.renameTitle(program.name)) {
            TextField(Strings.Program.name, text: $name)
                .labelsHidden()
                .accessibilityLabel(Strings.Program.name)
                .focused($isEditing)
            if let refusal, !name.isEmpty { Caution(text: refusal) }
        } buttons: {
            Button(Strings.Common.cancel, role: .cancel) { model.sheet = nil }.keyboardShortcut(.cancelAction)
            AsyncButton(Strings.Program.rename) { await model.rename(program, to: name) }
                .keyboardShortcut(.defaultAction)
                .disabled(refusal != nil)
        }
        .defaultFocus($isEditing, true)
    }
}

/// What the core accepts as a name, said before it is sent.
enum ProgramName {
    static let limit = 100

    /// Why this cannot be a name, or nil when it can.
    static func refusal(of text: String) -> String? {
        let name = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if name.isEmpty { return Strings.Program.nameMissing }
        if name.unicodeScalars.count > limit { return Strings.Program.nameTooLong(limit) }
        if name.hasControlCharacters { return Strings.Program.nameHasControlCharacters }
        return nil
    }
}

extension String {
    /// Line ends, tabs and the like, which come in by pasting.
    var hasControlCharacters: Bool { unicodeScalars.contains { $0.properties.generalCategory == .control } }
}

/// The warning before anything that stops a program by itself. Nothing when none is open.
struct ClosedFirst: View {
    @Environment(AppModel.self) private var model
    let program: ProgramView

    var body: some View {
        let open = model.openPrograms(with: program)
        if !open.isEmpty { Caution(text: Strings.Program.closedFirst(open.map(\.name))) }
    }
}
