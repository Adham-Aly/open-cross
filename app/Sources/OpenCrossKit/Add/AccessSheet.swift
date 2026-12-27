import CoreBindings
import SwiftUI

/// A file was dropped on a program that is not allowed to see it. A copy is always right; the folder is for those who want more.
struct AccessSheet: View {
    @Environment(AppModel.self) private var model
    let program: ProgramView
    let file: String
    @State private var writable = false

    private var folder: String { Format.fileName(Format.folder(of: file)) }

    var body: some View {
        ProgramSheet(program: program, title: Strings.Add.accessTitle(file: Format.fileName(file), program: program.name)) {
            Text(Strings.Add.accessDetail)
            VStack(alignment: .leading, spacing: 8) {
                Text(Strings.Add.orUseFolder(folder))
                Toggle(Strings.Add.allowWriting, isOn: $writable)
                ClosedFirst(program: program)
                AsyncButton(Strings.title(of: .addFolder)) { await model.addFolder(of: file, writable: writable, to: program) }
                    .padding(.top, 2)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(12)
            .background(.quinary, in: .rect(cornerRadius: 10))
        } buttons: {
            Button(Strings.Common.cancel, role: .cancel) { model.sheet = nil }.keyboardShortcut(.cancelAction)
            AsyncButton(Strings.title(of: .openCopy)) { await model.openCopy(of: file, with: program) }
                .keyboardShortcut(.defaultAction)
        }
    }
}
