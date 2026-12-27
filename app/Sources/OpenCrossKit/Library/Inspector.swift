import CoreBindings
import SwiftUI

/// Details of the selected program or job.
struct Inspector: View {
    @Environment(AppModel.self) private var model
    /// What it showed last. A hidden inspector is laid out like a visible one, so it stays as it is until it is shown again.
    @State private var lastSelection: String?

    var body: some View {
        let selection = model.showsDetails ? model.selection : lastSelection
        page(of: selection)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .modifier(LibraryDrop(target: { [model] _ in model.selectedProgram?.id }))
            .onChange(of: selection, initial: true) { lastSelection = selection }
            .onExitCommand { model.showsDetails = false }
    }

    @ViewBuilder private func page(of selection: String?) -> some View {
        if let program = selection.flatMap(model.program) {
            ProgramDetails(program: program)
        } else if let job = selection.flatMap(model.job) {
            JobDetails(job: job)
        } else {
            Text(Strings.LibraryPage.nothingSelected).foregroundStyle(.quiet).multilineTextAlignment(.center)
                .padding(20).capturable()
        }
    }
}

/// The frame of every page in the inspector: the card of the program again, what belongs right under its name, then groups.
struct DetailsPage<Header: View, Sections: View>: View {
    /// The program or job.
    let id: String
    let icon: ProgramIcon.Source
    let name: String
    var isGame = false
    /// Nil for a job.
    var rename: (() -> Void)?
    @ViewBuilder let header: Header
    @ViewBuilder let sections: Sections
    @State private var position = ScrollPosition()

    var body: some View {
        ScrollView {
            VStack(spacing: 14) {
                WithIcon(source: icon, size: 84) { icon in
                    VStack(spacing: 0) {
                        IconPicture(icon: icon, size: 84, isGame: isGame)
                            .compositingGroup().shadow(color: .black.opacity(0.22), radius: 9, y: 5)
                        NameTitle(name: name, rename: rename).padding(.top, 10)
                        header
                    }
                    .multilineTextAlignment(.center)
                    .padding(.horizontal, 14).padding(.vertical, 18)
                    .frame(maxWidth: .infinity)
                    .background { CardSurface(palette: icon?.palette ?? .neutral, light: nil) }
                    // The ground of the inspector lets things behind it shine through. A card has its own.
                    .environment(\.backgroundMaterial, nil)
                }
                sections
            }
            .padding([.horizontal, .bottom], 14).padding(.top, CardShape.top)
            .capturable()
        }
        // What scrolls ends below the title bar: under the button there its controls could be seen but not used.
        .clipped()
        .buttonBorderShape(.capsule)
        .environment(\.page, id)
        .scrollPosition($position)
        .onChange(of: id) { position.scrollTo(edge: .top) }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Strings.Shell.details)
    }
}

/// A click on the name renames, and a pencil says so.
private struct NameTitle: View {
    let name: String
    let rename: (() -> Void)?
    @State private var isUnderPointer = false

    var body: some View {
        if let rename {
            Button(action: rename) {
                words.overlay(alignment: .trailing) {
                    Image(systemName: "pencil").font(.callout).foregroundStyle(.quiet).offset(x: 19).opacity(isUnderPointer ? 1 : 0)
                }
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .onHover { isUnderPointer = $0 }
            .accessibilityLabel(name).accessibilityHint(Strings.LibraryPage.renameHint).accessibilityAddTraits(.isHeader)
        } else {
            words.accessibilityAddTraits(.isHeader)
        }
    }

    private var words: some View { Text(name).font(.title2.weight(.semibold)).lineLimit(3).help(name) }
}

/// Things that belong together in the inspector.
struct DetailsGroup<Content: View>: View {
    var title: String?
    @ViewBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if let title {
                Text(title).font(.callout.weight(.medium)).foregroundStyle(.quiet).padding(.leading, 12).accessibilityAddTraits(.isHeader)
            }
            VStack(alignment: .leading, spacing: 10) { content }
                .padding(12)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(.primary.opacity(0.045), in: .rect(cornerRadius: 14, style: .continuous))
        }
    }
}

/// Words on the left, a control on the right.
private struct DetailsRow<Control: View>: View {
    let title: String
    var detail: String?
    /// The name of a file can be very long; a sentence is always shown in full.
    var namesFile = false
    @ViewBuilder let control: Control

    var body: some View {
        HStack(spacing: 10) {
            VStack(alignment: .leading, spacing: 1) {
                Text(title).lineLimit(namesFile ? 2 : nil).truncationMode(.middle)
                if let detail {
                    Text(detail).font(.callout).foregroundStyle(.quiet).lineLimit(namesFile ? 1 : nil).truncationMode(.middle)
                }
            }
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
            control.fixedSize()
        }
    }
}

private struct ProgramDetails: View {
    @Environment(AppModel.self) private var model
    let program: ProgramView
    @State private var showsAllMore = false

    var body: some View {
        DetailsPage(
            id: program.id, icon: .file(program.iconPath), name: program.name, isGame: program.isGame,
            rename: model.canRun(.rename, on: program) ? { Task { await model.run(.rename, on: program) } } : nil
        ) {
            header(model.asShown(program))
        } sections: {
            let work = program.fixing ? nil : model.work(on: program)
            if let problem = program.problem {
                // What is being added belongs to what is missing.
                DetailsGroup {
                    ProblemText(
                        message: problem, subject: .program(program.id), work: problem.missing.isEmpty ? nil : work, canClose: !program.isFromNewer)
                }
            }
            if let work, program.problem?.missing.isEmpty ?? true || !work.phase.isActive { JobSections(job: work) }
            if program.reopening {
                DetailsGroup { BusyText(title: Strings.Program.reopening(program.name), detail: Strings.Program.reopeningDetail) }
            }
            if let message = program.notResponding {
                DetailsGroup {
                    ProblemText(
                        message: message, subject: .program(program.id), canClose: false,
                        tone: program.mayShowNothing || program.isStalled ? .question : program.isWithoutWindow ? .note : .fault)
                }
            }
            if let message = program.engineNotice {
                DetailsGroup {
                    if model.isMoving(program) {
                        BusyText(title: Strings.Program.moving, detail: Strings.Program.movingDetail)
                    } else {
                        ProblemText(message: message, subject: .program(program.id), canClose: false, tone: .note)
                    }
                }
            }
            if let news = program.news {
                DetailsGroup { NoticeText(text: news) { await model.readNews(of: program) } }
            }
            if let notice = program.notice { DetailsGroup { NoticeText(text: notice) } }
            if !program.isFromNewer { settings }
            files
            if !program.isFromNewer { more }
            VStack(spacing: 8) { ForEach([ProgramCommand.tryFix, .advanced, .delete].filter { model.canRun($0, on: program) }, id: \.self, content: button) }
                .controlSize(.large).padding(.top, 2)
        }
        .task(id: PlacesKey(program: program.id, isBusy: program.isBusy)) { await model.findPlaces(of: program) }
    }

    @ViewBuilder private var settings: some View {
        DetailsGroup {
            if program.restartNeeded {
                DetailsRow(title: Strings.LibraryPage.restartNeeded) {
                    Button(Strings.Common.restartNow) { model.askToRestart(program) }
                }
                Divider()
            }
            resolution
            Divider()
            DetailsRow(title: Strings.LibraryPage.window) { HelpButton(topic: .window).controlSize(.small) }
            if let file = program.mainFile {
                Divider()
                DetailsRow(title: Strings.LibraryPage.mainFile, detail: Format.fileName(file), namesFile: true) {
                    AsyncButton(Strings.LibraryPage.change) { await model.askForStartFile(of: program) }
                        .accessibilityLabel("\(Strings.LibraryPage.change) \(Strings.LibraryPage.mainFile)")
                }
            }
            if program.setupFiles > 0 {
                Divider()
                DetailsRow(title: Strings.LibraryPage.setupFiles, detail: Strings.LibraryPage.cameWith(program.setupFiles)) {
                    AsyncButton(Strings.LibraryPage.run) { await model.askForSetupFiles(of: program) }
                        .accessibilityLabel("\(Strings.LibraryPage.run) \(Strings.LibraryPage.setupFiles)")
                }
            }
        }
        folders
    }

    /// They can have changed when it was open.
    private struct PlacesKey: Equatable {
        let program: ProgramView.ID
        let isBusy: Bool
    }

    @ViewBuilder private func header(_ program: ProgramView) -> some View {
        let day = program.lastOpened.map { Strings.LibraryPage.lastOpened(Format.dayInSentence($0, now: model.today)) }
        StatusLine(program: program, idle: day, hasNotice: false)
            .font(.callout).padding(.top, 2)
        // With a problem its first answer stands out, not opening it once more.
        if !program.isFromNewer {
            ProgramButtons(program: program, isProminent: program.problem == nil, hasStopWhileOpening: true).padding(.top, 14)
        }
    }

    private var resolution: some View {
        let detail = program.isBusy ? Strings.LibraryPage.nextTime : Strings.LibraryPage.highResolutionDetail
        return DetailsRow(title: Strings.LibraryPage.highResolution, detail: detail) {
            Toggle(
                Strings.LibraryPage.highResolution,
                isOn: Binding(get: { program.settings.highResolution }, set: { on in Task { await model.setHighResolution(on, for: program) } })
            )
            .toggleStyle(.switch).labelsHidden()
        }
    }

    private var folders: some View {
        DetailsGroup(title: Strings.LibraryPage.folders) {
            ForEach(program.folders) { folder in
                let name = Format.fileName(folder.path)
                DetailsRow(title: name, detail: Strings.LibraryPage.access(folder.letter, writable: folder.writable), namesFile: true) {
                    AsyncButton(action: { await model.remove(folder, from: program) }) {
                        Label(Strings.LibraryPage.removeFolder(name), systemImage: "minus.circle").labelStyle(.iconOnly)
                    }
                    .buttonStyle(.borderless)
                    .help(Strings.LibraryPage.removeFolder(name))
                }
                .help(folder.path)
                Divider()
            }
            if program.folders.isEmpty {
                Text(Strings.LibraryPage.noFolders).font(.callout).foregroundStyle(.quiet).fixedSize(horizontal: false, vertical: true)
            }
            AsyncButton(Strings.LibraryPage.addFolder) { await model.addFolder(to: program) }
        }
    }

    @ViewBuilder private var files: some View {
        let places = shownPlaces
        if !places.isEmpty || program.launcherPath != nil || !program.additions.isEmpty || !program.earlierSaves.isEmpty {
            DetailsGroup(title: Strings.LibraryPage.filesAndSaves) {
                ForEach(places, id: \.path) { place in
                    if place != places.first { Divider() }
                    placeRow(place, isOneOfSeveral: places.count { $0.kind == place.kind } > 1)
                }
                if !program.earlierSaves.isEmpty {
                    if !places.isEmpty { Divider() }
                    let copies = program.earlierSaves
                    DetailsRow(title: Strings.EarlierSaves.row(copies), detail: Strings.EarlierSaves.rowDetail(copies, now: model.today)) {
                        Button(Strings.EarlierSaves.bringBack) { model.sheet = .earlierSaves(program) }
                            .accessibilityLabel(Strings.EarlierSaves.command(copies))
                    }
                    LargeCopies(program: program)
                }
                if !program.additions.isEmpty {
                    if !places.isEmpty || !program.earlierSaves.isEmpty { Divider() }
                    let titles = program.additions.map(\.title)
                    DetailsRow(title: Strings.LibraryPage.addedFiles, detail: Strings.LibraryPage.added(titles), namesFile: true) {
                        Button(Strings.LibraryPage.removeAdded) { model.sheet = .removeAdditions(program) }
                            .accessibilityLabel("\(Strings.LibraryPage.removeAdded) \(Strings.LibraryPage.addedFiles)")
                    }
                    .help(titles.joined(separator: "\n"))
                }
                if !places.isEmpty || !program.additions.isEmpty || !program.earlierSaves.isEmpty, program.launcherPath != nil { Divider() }
                if let launcher = program.launcherPath {
                    let name = Format.fileName(launcher)
                    shownInFinder(Strings.LibraryPage.macApp, name, help: name) { model.showLauncher(of: program) }
                }
            }
        }
    }

    private func placeRow(_ place: PlaceView, isOneOfSeveral: Bool) -> some View {
        let title = Strings.LibraryPage.title(of: place.kind, isGame: program.isGame)
        let size = place.bytes > 0 ? Format.bytes(place.bytes) : nil
        let detail = isOneOfSeveral ? place.title : place.kind == .registry ? Strings.LibraryPage.keptByWindows : size
        return DetailsRow(title: title, detail: detail, namesFile: true) {
            let button = place.kind == .registry ? Strings.Common.show : Strings.Common.showInFinder
            AsyncButton(button) { await model.show(place, of: program) }.help(place.path).accessibilityLabel("\(button), \(title)")
        }
    }

    /// Until the core has looked, the one that is known. The files of a game of Steam are with those of all other games.
    private var shownPlaces: [PlaceView] {
        if let places = model.places, places.program == program.id { return places.found }
        if program.isSteamGame { return [] }
        let kind = program.isSteam ? PlaceKind.steamGames : .files
        return [PlaceView(kind: kind, title: "", path: program.filesPath, bytes: program.filesBytes ?? 0)]
    }

    /// Something of the program that Finder can show.
    private func shownInFinder(_ title: String, _ detail: String?, help: String, show: @escaping () -> Void) -> some View {
        DetailsRow(title: title, detail: detail, namesFile: true) {
            Button(Strings.Common.showInFinder, action: show).help(help).accessibilityLabel("\(Strings.Common.showInFinder), \(title)")
        }
    }

    @ViewBuilder private var more: some View {
        let hidden = model.hiddenPrograms(besides: program)
        // The core puts the likely ones first.
        let shown = showsAllMore ? hidden : Array(hidden.prefix(Self.shownAtFirst))
        if !hidden.isEmpty {
            DetailsGroup(title: Strings.LibraryPage.more) {
                ForEach(shown) { other in
                    if other.id != hidden.first?.id { Divider() }
                    Text(other.name).fixedSize(horizontal: false, vertical: true)
                    HStack {
                        let open = Strings.LibraryPage.title(of: .open, on: other)
                        AsyncButton(open) { await model.open(other) }.accessibilityLabel("\(open) \(other.name)")
                        AsyncButton(Strings.LibraryPage.showInLibrary) { await model.setShown(other, true) }
                            .accessibilityLabel("\(Strings.LibraryPage.showInLibrary), \(other.name)")
                    }
                }
                Divider()
                HStack {
                    if shown.count < hidden.count { Button(Strings.LibraryPage.showAll(hidden.count)) { showsAllMore = true } }
                    Spacer(minLength: 0)
                    if program.mainFile != nil {
                        AsyncButton(Strings.LibraryPage.otherFile) { await model.askForOtherFile(of: program) }
                    }
                }
                .buttonStyle(.link)
            }
            .onChange(of: program.id) { showsAllMore = false }
        }
    }

    private static let shownAtFirst = 5

    private func button(_ command: ProgramCommand) -> some View {
        AsyncButton(role: command == .delete ? .destructive : nil) {
            await model.run(command, on: program)
        } label: {
            Text(Strings.LibraryPage.title(of: command, on: program)).frame(maxWidth: .infinity)
        }
    }
}
