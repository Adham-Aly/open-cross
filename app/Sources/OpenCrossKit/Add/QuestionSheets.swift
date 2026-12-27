import CoreBindings
import SwiftUI

/// "Add “Tools” to “Textsmith”?" Asked only when the files themselves do not tell.
struct BelongsSheet: View {
    @Environment(AppModel.self) private var model
    let dropped: AppModel.DroppedOn

    var body: some View {
        let program = dropped.program
        ProgramSheet(program: program, title: Strings.Add.belongsTitle(dropped.name, program.name), width: 500) {
            Text(Strings.Add.belongsDetail(program.name, isNew: dropped.isNew))
        } buttons: {
            AsyncButton(Strings.Common.cancel, role: .cancel) { await model.leaveOpen(dropped) }.keyboardShortcut(.cancelAction)
            // The likely answer stands right.
            answer(belongs: dropped.isNew)
            answer(belongs: !dropped.isNew)
        }
        .interactiveDismissDisabled()
    }

    @ViewBuilder private func answer(belongs: Bool) -> some View {
        let title = belongs ? Strings.Add.addTo(dropped.program.name) : Strings.Add.asNewProgram
        let button = AsyncButton(action: { await model.answer(dropped, belongs: belongs) }) { Text(title).lineLimit(1).truncationMode(.middle) }
        if belongs != dropped.isNew { button.keyboardShortcut(.defaultAction) } else { button }
    }
}

/// An archive that cannot be opened without its password.
struct PasswordSheet: View {
    @Environment(AppModel.self) private var model
    let job: JobView
    @State private var password = ""
    @FocusState private var isEditing: Bool

    var body: some View {
        if case .password(let archive, let isWrong)? = job.question {
            SheetLayout {
                SheetHeader(title: Strings.Add.passwordTitle(archive), detail: Strings.Add.passwordDetail) { AddPicture(kind: .archive, size: 64) }
                VStack(alignment: .leading, spacing: 6) {
                    SecureField(Strings.Add.password, text: $password).labelsHidden().accessibilityLabel(Strings.Add.password).focused($isEditing)
                    if isWrong, password.isEmpty {
                        Caution(text: Strings.Add.wrongPassword)
                    } else {
                        Text(Strings.Add.passwordStays).font(.callout).foregroundStyle(.quiet)
                    }
                }
            } buttons: {
                AsyncButton(Strings.Common.cancel, role: .cancel) { await model.cancelChoice(for: job) }.keyboardShortcut(.cancelAction)
                AsyncButton(Strings.Add.continueButton) { await model.answer(password: password, for: job) }
                    .keyboardShortcut(.defaultAction).disabled(password.isEmpty)
            }
            .defaultFocus($isEditing, true)
            .interactiveDismissDisabled()
        }
    }
}

/// A program that was taken out of its folder and cannot start like that. Added anyway, it says what it lacks and takes the files.
struct LoneProgramSheet: View {
    @Environment(AppModel.self) private var model
    let offer: Offer

    var body: some View {
        let name = Format.fileName(offer.path)
        // To ask for the folder is of no use when the person has given it. An .exe brings along the folder it lies in, which
        // nobody has named: this may be the wrong place for it.
        let isWholeFolder = offer.copiesFolder?.hasPrefix(Strings.Common.quoted(name)) == true
        SheetLayout(help: isWholeFolder ? .missingFile : .wholeFolder) {
            SheetHeader(
                title: isWholeFolder ? Strings.Add.folderIncomplete(offer.title) : Strings.Add.filesMissing,
                detail: Strings.Add.filesMissingDetail(name, offer.missing, isWholeFolder: isWholeFolder)
            ) {
                ProgramIcon(source: .data(offer.iconPng), size: 64)
            }
        } buttons: {
            Button(Strings.Common.cancel, role: .cancel) { model.sheet = nil }.keyboardShortcut(.cancelAction)
            AsyncButton(Strings.Add.addAnyway) { await model.accept(offer, bottle: nil, showInstaller: false) }
            Button(isWholeFolder ? Strings.LibraryPage.addMissing(offer.missing.count) : Strings.title(of: .chooseFile)) {
                Task { await model.chooseMissing(for: offer) }
            }
            .keyboardShortcut(.defaultAction)
        }
    }
}

/// "Which program is it for?" Microsoft's installers are of no use alone.
struct ComponentsSheet: View {
    @Environment(AppModel.self) private var model
    let offer: Offer
    @State private var selection: ProgramView.ID?
    @FocusState private var isListFocused: Bool

    init(offer: Offer) {
        self.offer = offer
        _selection = State(initialValue: offer.neededBy.first)
    }

    var body: some View {
        let programs = model.programs(for: offer)
        SheetLayout {
            SheetHeader(title: Strings.Add.componentsTitle, detail: Strings.Add.componentsDetail(Format.fileName(offer.path))) {
                AddPicture(kind: .installer, size: 64)
            }
            List(programs, selection: $selection) { program in
                HStack(spacing: 8) {
                    ProgramIcon(source: .file(program.iconPath), size: 28)
                    Text(program.name).lineLimit(1).truncationMode(.middle)
                    Spacer(minLength: 8)
                    if offer.neededBy.contains(program.id) { Text(Strings.Add.needsIt).font(.callout).foregroundStyle(.quiet) }
                }
                .frame(height: 34)
                .accessibilityElement(children: .combine)
            }
            .listStyle(.plain)
            .contextMenu(forSelectionType: ProgramView.ID.self) { _ in
            } primaryAction: { chosen in
                Task { await add(to: chosen.first) }
            }
            .frame(height: Self.listHeight(of: programs.count))
            .clipShape(.rect(cornerRadius: 10, style: .continuous))
            .overlay { RoundedRectangle(cornerRadius: 10, style: .continuous).strokeBorder(.separator) }
            .focused($isListFocused)
            .defaultFocus($isListFocused, true)
            .accessibilityLabel(Strings.Add.choices)
        } buttons: {
            Button(Strings.Common.cancel, role: .cancel) { model.sheet = nil }.keyboardShortcut(.cancelAction)
            AsyncButton(Strings.Add.add) { await add(to: selection) }.keyboardShortcut(.defaultAction).disabled(selection == nil)
        }
    }

    /// As high as its rows. From the seventh on it scrolls, and half a row shows that there is more.
    nonisolated static func listHeight(of rows: Int) -> CGFloat { rows > 6 ? 6.5 * 42 : CGFloat(max(rows, 2)) * 42 + 4 }

    private func add(to id: ProgramView.ID?) async {
        if let program = id.flatMap(model.program) { await model.accept(components: offer, for: program) }
    }
}

extension AppModel {
    /// Those that can take what is offered, the last used first.
    func programs(for offer: Offer) -> [ProgramView] {
        let bottles = Set(offer.bottles.map(\.id))
        return library.programs.filter { bottles.contains($0.bottle) && ($0.isMain || offer.neededBy.contains($0.id)) }
            .sorted { ($0.lastOpened ?? 0, $1.name) > ($1.lastOpened ?? 0, $0.name) }
    }
}
