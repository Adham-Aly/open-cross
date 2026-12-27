import CoreBindings
import SwiftUI

/// What came with a program and is meant to be run once: components from Microsoft and others. For a program that does not start,
/// after everything that needs no answer was tried.
struct SetupFilesSheet: View {
    @Environment(AppModel.self) private var model
    let program: ProgramView
    let files: [SetupFile]
    @State private var chosen: Set<SetupFile.ID>

    init(program: ProgramView, files: [SetupFile]) {
        self.program = program
        self.files = files
        _chosen = State(initialValue: Set(files.filter(\.isLikely).map(\.id)))
    }

    var body: some View {
        ProgramSheet(program: program, title: Strings.Program.setupFilesTitle(program.name), width: 520, help: .setupFiles) {
            Text(Strings.Program.setupFilesDetail(knows: files.contains(where: \.isLikely)))
            ScrollView {
                VStack(spacing: 0) {
                    ForEach(files) { file in
                        if file.id != files.first?.id { Divider().padding(.leading, 34) }
                        row(file)
                    }
                }
                .capturable()
            }
            .scrollBounceBehavior(.basedOnSize)
            .fadesWhereItGoesOn()
            .frame(height: min(CGFloat(files.count) * Self.rowHeight, 5.5 * Self.rowHeight))
            .background(.primary.opacity(0.045), in: .rect(cornerRadius: 12, style: .continuous))
            .clipShape(.rect(cornerRadius: 12, style: .continuous))
            Text(Strings.Program.setupFilesBack).font(.callout).foregroundStyle(.quiet)
            ClosedFirst(program: program)
        } buttons: {
            Button(Strings.Common.cancel, role: .cancel) { model.sheet = nil }.keyboardShortcut(.cancelAction)
            // In the order they are listed, which is the one the core wants them run in.
            AsyncButton(Strings.Program.runSetupFiles(chosen.count)) {
                await model.run(files.filter { chosen.contains($0.id) }.map(\.path), for: program)
            }
            .keyboardShortcut(.defaultAction).disabled(chosen.isEmpty)
        }
    }

    private static let rowHeight: CGFloat = 50

    private func row(_ file: SetupFile) -> some View {
        Toggle(isOn: Binding(get: { chosen.contains(file.id) }, set: { if $0 { chosen.insert(file.id) } else { chosen.remove(file.id) } })) {
            HStack(spacing: 8) {
                VStack(alignment: .leading, spacing: 1) {
                    Text(file.name).lineLimit(1).truncationMode(.middle)
                    Text(file.description).font(.callout).foregroundStyle(.quiet).lineLimit(1).truncationMode(.tail)
                }
                Spacer(minLength: 8)
                if file.wasRun { Label(Strings.Program.wasRun, systemImage: "checkmark").font(.callout).foregroundStyle(.quiet) }
            }
            .contentShape(.rect)
        }
        .toggleStyle(.checkbox)
        .padding(.horizontal, 12).frame(height: Self.rowHeight)
        .help(file.path)
    }
}
