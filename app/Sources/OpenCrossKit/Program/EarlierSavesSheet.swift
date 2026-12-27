import CoreBindings
import SwiftUI

/// Brings back one of the copies that were made of a program's saves before an update, or before others were brought back.
struct EarlierSavesSheet: View {
    @Environment(AppModel.self) private var model
    let program: ProgramView
    /// Nothing may be pressed while files change their places.
    let isWorking: Bool
    @State private var chosen: String?

    var body: some View {
        if isWorking {
            ProgramSheet(program: program, title: Strings.EarlierSaves.working) {
                Waiting(text: Strings.Delete.canTakeAMinute)
            } buttons: {
            }
            .interactiveDismissDisabled()
        } else {
            question
        }
    }

    @ViewBuilder private var question: some View {
        let copies = program.earlierSaves
        let copy = copies.first { $0.id == chosen } ?? copies.suggested
        ProgramSheet(program: program, title: Strings.EarlierSaves.title(program.name, copies), width: 460) {
            if copies.count > 1 {
                Picker(Strings.EarlierSaves.row(copies), selection: Binding(get: { copy?.id }, set: { chosen = $0 })) {
                    ForEach(copies) { choice in
                        Text("\(Format.dayAndTime(choice.from))\n\(Text(Strings.EarlierSaves.reason(choice)).font(.callout).foregroundStyle(.quiet))")
                            .tag(String?.some(choice.id))
                    }
                }
                .pickerStyle(.radioGroup).labelsHidden()
            }
            if let copy { Text(Strings.EarlierSaves.what(at: Format.dayAndTime(copy.from))) }
            if program.isSteam {
                Text(Strings.EarlierSaves.aboutSteam)
                Text(Strings.EarlierSaves.notOfSteam)
            } else if let others = copy.map(others), !others.isEmpty {
                Text(Strings.EarlierSaves.alsoOf(others.map(\.name)))
            }
            // Of Steam's own folder nothing goes back at all.
            if let copy, copy.updatedSince, !program.isSteam { Text(Strings.EarlierSaves.updatedSince) }
            Text(Strings.EarlierSaves.presentStay).foregroundStyle(.quiet)
            ClosedFirst(program: program)
        } buttons: {
            Button(Strings.Common.cancel, role: .cancel) { model.sheet = nil }.keyboardShortcut(.cancelAction)
            AsyncButton(Strings.EarlierSaves.accept) { if let copy { await model.bringEarlierSavesBack(copy, to: program) } }
                .keyboardShortcut(.defaultAction).disabled(copy == nil)
        }
    }

    /// Not what was installed later into the same place: its saves are left alone.
    private func others(in copy: EarlierSaves) -> [ProgramView] {
        model.otherPrograms(deletedWith: program).filter { $0.shown && $0.earlierSaves.contains { $0.id == copy.id } }
    }
}

/// Copies from 1 GB on are worth a word about when they go.
struct LargeCopies: View {
    @Environment(AppModel.self) private var model
    let program: ProgramView

    var body: some View {
        let copies = program.earlierSaves
        if copies.reduce(0, { $0 + $1.bytes }) >= 1_000_000_000 {
            let isShared = program.shown && model.otherPrograms(deletedWith: program).contains(where: \.shown)
            Text(Strings.EarlierSaves.areLarge(copies.count, of: program, shared: isShared))
                .font(.callout).foregroundStyle(.quiet).fixedSize(horizontal: false, vertical: true)
        }
    }
}
