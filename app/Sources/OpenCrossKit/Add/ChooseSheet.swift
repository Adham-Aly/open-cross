import CoreBindings
import SwiftUI

/// "Which one starts “Ember Rally”?" Asked while a folder is added, and again when another file should start it. A click on a row is
/// the answer.
struct ChooseSheet: View {
    enum Subject: Equatable {
        case job(JobView)
        case program(ProgramView)
        /// To open one of its files once, without changing what starts it.
        case other(ProgramView)
    }

    @Environment(AppModel.self) private var model
    let subject: Subject
    let choices: ProgramChoices
    @State private var search = ""
    /// More of the likely ones than fit, and the unlikely ones.
    @State private var showsAll = false
    @State private var showsOthers: Bool
    /// Where the arrow keys are. Nothing at first: no answer is given in advance.
    @State private var pointed: FoundProgram.ID?
    @FocusState private var focus: Place?

    private enum Place { case search, list }

    init(_ subject: Subject, _ files: [FoundProgram]) {
        self.subject = subject
        let program: ProgramView? =
            switch subject {
            case .program(let program), .other(let program): program
            case .job: nil
            }
        let inUse = program.flatMap { files.first(where: $0.isStarted) }
        choices = ProgramChoices(files, inUse: inUse?.id)
        _showsOthers = State(initialValue: choices.likely.isEmpty)
    }

    var body: some View {
        VStack(spacing: 0) {
            header
            if choices.isLong {
                SearchField(text: $search, prompt: Strings.Add.searchFiles).focused($focus, equals: .search)
                    .onKeyPress(phases: [.down, .repeat], action: press).padding(.top, 14)
            }
            list.padding(.top, 14).padding(.horizontal, -2)
            buttons.padding(.top, 14)
        }
        .padding(20).frame(width: 540)
        .onAppear { focus = choices.isLong ? .search : .list }
        .onChange(of: search) { pointed = search.isEmpty ? nil : shown.first?.id }
        .interactiveDismissDisabled(isAdding)
    }

    private var shown: [FoundProgram] { choices.shown(search: search, all: showsAll, withOthers: showsOthers) }

    private var isAdding: Bool { if case .job = subject { true } else { false } }

    private var header: some View {
        HStack(spacing: 14) {
            switch subject {
            case .job(let job):
                if job.iconPath == nil { AddPicture(kind: .folder, size: 64) } else { ProgramIcon(source: model.icon(of: job), size: 64) }
                let isOne = choices.isOne
                words(isOne ? Strings.Add.chooseOneTitle(job.title) : Strings.Add.chooseTitle(job.title), isOne ? Strings.Add.chooseOneDetail : Strings.Add.chooseDetail)
            case .program(let program):
                ProgramIcon(source: .file(program.iconPath), size: 64)
                words(Strings.Add.chooseTitle(program.name), Strings.Add.startFileDetail)
            case .other(let program):
                ProgramIcon(source: .file(program.iconPath), size: 64)
                words(Strings.Add.otherFileTitle(program.name), Strings.Add.otherFileDetail)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func words(_ title: String, _ detail: String) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(title).font(.title2.weight(.bold)).lineLimit(2).accessibilityAddTraits(.isHeader)
            Text(detail).foregroundStyle(.quiet).fixedSize(horizontal: false, vertical: true)
        }
    }

    private var list: some View {
        let shown = shown
        let hasMore = search.isEmpty && !showsAll && choices.hidesSome
        let hasOthers = search.isEmpty && !choices.others.isEmpty && !choices.likely.isEmpty
        return ScrollViewReader { reader in
            ScrollView {
                LazyVStack(spacing: 6) {
                    if shown.isEmpty { Text(Strings.Add.noFiles(search)).foregroundStyle(.quiet).padding(.vertical, 24) }
                    ForEach(shown) { file in
                        if hasOthers, file.id == choices.others.first?.id {
                            if hasMore { moreTitle }
                            othersTitle
                        }
                        ChoiceRow(file: file, mark: mark(of: file), isPointed: pointed == file.id) { await choose(file) }
                    }
                    if !showsOthers || !hasOthers {
                        if hasMore { moreTitle }
                        if hasOthers { othersTitle }
                    }
                }
                .padding(2)
                .capturable()
            }
            .scrollBounceBehavior(.basedOnSize)
            .fadesWhereItGoesOn()
            .onChange(of: pointed) { if let pointed { reader.scrollTo(pointed) } }
        }
        .frame(height: ProgramChoices.height(rows: shown.count, titles: (hasMore ? 1 : 0) + (hasOthers ? 1 : 0)))
        .focusable(interactions: .edit).focusEffectDisabled().focused($focus, equals: .list)
        .onKeyPress(phases: [.down, .repeat], action: press)
        .accessibilityElement(children: .contain).accessibilityLabel(Strings.Add.choices)
    }

    private var moreTitle: some View {
        TitleRow(text: Strings.Add.allPrograms(choices.likely.count), isOpen: false) { showsAll = true }
    }

    /// Helpers and set-up files. Almost never the answer, so they stay out of the way.
    private var othersTitle: some View {
        TitleRow(text: Strings.Add.otherFiles(choices.others.count), isOpen: showsOthers) { showsOthers.toggle() }
            .accessibilityValue(showsOthers ? Strings.Add.shown : Strings.Add.hidden)
    }

    private var buttons: some View {
        HStack {
            if case .program(let program) = subject {
                AsyncButton(Strings.Add.anotherFile) { await model.chooseStartFile(of: program) }
            }
            Spacer()
            AsyncButton(Strings.Common.cancel, role: .cancel) {
                if case .job(let job) = subject { await model.cancelChoice(for: job) } else { model.sheet = nil }
            }
            .keyboardShortcut(.cancelAction)
        }
    }

    /// What starts it now, and what we would choose. They can be two.
    private func mark(of file: FoundProgram) -> ChoiceRow.Mark? {
        file.id == choices.inUse ? .inUse : file.isBest ? .suggested : nil
    }

    private func press(_ key: KeyPress) -> KeyPress.Result {
        let shown = shown
        switch key.key {
        case .downArrow: pointed = choices.next(after: pointed, in: shown, by: 1)
        case .upArrow: pointed = choices.next(after: pointed, in: shown, by: -1)
        case .return:
            guard let file = shown.first(where: { $0.id == pointed }) else { return .ignored }
            Task { await choose(file) }
        default: return .ignored
        }
        return .handled
    }

    private func choose(_ file: FoundProgram) async {
        switch subject {
        case .job(let job): await model.choose(file, for: job)
        case .program(let program): await model.start(program, with: file.path)
        case .other(let program): await model.open(file.path, of: program)
        }
    }
}

/// The files of a folder in the order they are offered.
struct ProgramChoices: Equatable {
    let likely: [FoundProgram]
    let others: [FoundProgram]
    let inUse: FoundProgram.ID?

    /// The order is that of the core, but what we suggest and what is in use never hide.
    init(_ files: [FoundProgram], inUse: FoundProgram.ID? = nil) {
        self.inUse = inUse
        func isOpen(_ file: FoundProgram) -> Bool { file.isLikely || file.isBest || file.id == inUse }
        likely = files.filter(\.isBest) + files.filter { isOpen($0) && !$0.isBest }
        others = files.filter { !isOpen($0) }
    }

    /// Asking which would be odd.
    var isOne: Bool { likely.count == 1 }

    /// More than one can take in at a glance.
    var isLong: Bool { likely.count + others.count > 8 }

    /// With more, "Other files" would be out of sight.
    private static let likelyAtFirst = 4
    /// One more is not worth a click.
    var hidesSome: Bool { likely.count > Self.likelyAtFirst + 1 }

    func shown(search: String, all: Bool, withOthers: Bool) -> [FoundProgram] {
        let words = search.split(separator: " ")
        guard !words.isEmpty else {
            let first = all || !hidesSome ? likely
                : likely.prefix(Self.likelyAtFirst) + likely.dropFirst(Self.likelyAtFirst).filter { $0.id == inUse }
            return withOthers ? first + others : first
        }
        return (likely + others).filter { file in
            words.allSatisfy { word in [file.name, file.description, file.folder].contains { $0.localizedStandardContains(word) } }
        }
    }

    func next(after id: FoundProgram.ID?, in shown: [FoundProgram], by step: Int) -> FoundProgram.ID? {
        guard !shown.isEmpty else { return nil }
        guard let index = shown.firstIndex(where: { $0.id == id }) else { return step > 0 ? shown.first?.id : shown.last?.id }
        return shown[min(max(index + step, 0), shown.count - 1)].id
    }

    static let rowHeight: CGFloat = 54
    static let titleHeight: CGFloat = 30
    /// As high as its rows. A longer list shows half a row, so that one sees that there is more, and the sheet still fits into a
    /// window of the usual size.
    static func height(rows: Int, titles: Int) -> CGFloat {
        let all = CGFloat(max(rows, 1)) * (rowHeight + 6) + CGFloat(titles) * (titleHeight + 6) - 2
        return min(all, 5.4 * (rowHeight + 6))
    }
}

/// Shows more rows below it.
private struct TitleRow: View {
    let text: String
    let isOpen: Bool
    let press: @MainActor () -> Void

    var body: some View {
        Button(action: press) {
            HStack(spacing: 6) {
                Image(systemName: "chevron.right").imageScale(.small).rotationEffect(.degrees(isOpen ? 90 : 0))
                Text(text).font(.callout.weight(.medium))
                Spacer()
            }
            .foregroundStyle(.quiet).padding(.horizontal, 10).frame(height: ProgramChoices.titleHeight).contentShape(.rect)
        }
        .buttonStyle(.plain).focusable(false)
    }
}

/// One file. All of it is the button.
private struct ChoiceRow: View {
    enum Mark { case suggested, inUse }

    @Environment(\.colorSchemeContrast) private var contrast
    let file: FoundProgram
    let mark: Mark?
    let isPointed: Bool
    let choose: @MainActor () async -> Void
    @State private var isUnderPointer = false

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 12, style: .continuous)
        let isLit = isPointed || isUnderPointer
        AsyncButton(action: choose) {
            HStack(spacing: 12) {
                ProgramIcon(source: .file(file.iconPath), size: 38)
                VStack(alignment: .leading, spacing: 1) {
                    HStack(spacing: 8) {
                        Text(file.name).fontWeight(.medium).lineLimit(1).truncationMode(.middle)
                        if let mark { badge(mark) }
                    }
                    let detail = Strings.Add.detail(of: file)
                    if !detail.isEmpty { Text(detail).font(.callout).foregroundStyle(.quiet).lineLimit(1).truncationMode(.middle) }
                }
                Spacer(minLength: 8)
                Image(systemName: "chevron.right").font(.callout.weight(.semibold))
                    .foregroundStyle(isLit ? AnyShapeStyle(.tint) : AnyShapeStyle(.tertiary))
            }
            .padding(.horizontal, 12).frame(height: ProgramChoices.rowHeight)
            .background(ground(isLit), in: shape)
            .overlay {
                if isPointed {
                    shape.strokeBorder(.tint, lineWidth: 2.5)
                } else if mark == .suggested {
                    shape.strokeBorder(.tint.opacity(contrast == .increased ? 1 : 0.45), lineWidth: contrast == .increased ? 1.5 : 1)
                } else if contrast == .increased {
                    shape.strokeBorder(.primary, lineWidth: 1)
                }
            }
            .contentShape(shape)
        }
        .buttonStyle(.plain).focusable(false)
        .onHover { isUnderPointer = $0 }
        .help(file.path)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel([file.name, Strings.Add.detail(of: file)].filter { !$0.isEmpty }.joined(separator: ", "))
        .accessibilityValue(mark.map(words) ?? "")
        .accessibilityAddTraits(isPointed ? [.isButton, .isSelected] : .isButton)
        .accessibilityAction { Task { await choose() } }
    }

    private func ground(_ isLit: Bool) -> AnyShapeStyle {
        if mark == .suggested { return AnyShapeStyle(.tint.opacity(isLit ? 0.18 : 0.09)) }
        return AnyShapeStyle(.primary.opacity(isLit ? 0.1 : 0.045))
    }

    private func words(_ mark: Mark) -> String { mark == .suggested ? Strings.Add.suggested : Strings.Add.inUse }

    private func badge(_ mark: Mark) -> some View {
        Text(words(mark)).font(.caption.weight(.semibold)).fixedSize()
            .foregroundStyle(mark == .suggested ? AnyShapeStyle(.white) : AnyShapeStyle(.quiet))
            .padding(.horizontal, 7).padding(.vertical, 2)
            .background(mark == .suggested ? AnyShapeStyle(.tint) : AnyShapeStyle(.primary.opacity(0.1)), in: .capsule)
    }
}

/// As the one in a toolbar, for inside a sheet.
private struct SearchField: View {
    @Binding var text: String
    let prompt: String

    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: "magnifyingglass").foregroundStyle(.quiet).accessibilityHidden(true)
            TextField(prompt, text: $text).textFieldStyle(.plain).labelsHidden().accessibilityLabel(prompt)
            if !text.isEmpty {
                Button { text = "" } label: { Label(Strings.Add.clearSearch, systemImage: "xmark.circle.fill").labelStyle(.iconOnly) }
                    .buttonStyle(.plain).foregroundStyle(.quiet)
            }
        }
        .padding(.horizontal, 10).frame(height: 32)
        .background(.primary.opacity(0.06), in: .capsule)
    }
}
