import CoreBindings
import Foundation

/// A file whose sheet has not been shown yet.
struct WaitingFile: Equatable {
    let path: String
    /// The window has said that it will be added after the set-up.
    var isPromised = false
}

extension AppModel {
    // MARK: Which page the main window shows

    enum Screen: Equatable {
        case moveToApplications
        case starting
        /// The core could not start at all, for example on an old macOS.
        case cannotStart(UiMessage)
        case welcome(downloadBytes: UInt64, diskBytes: UInt64)
        case settingUp(JobView)
        case setupFailed(UiMessage, Subject)
        case empty
        case library
        /// Our data is being removed, or gone.
        case leaving
    }

    var screen: Screen {
        if isTranslocated { return .moveToApplications }
        if isLeaving { return .leaving }
        switch phase {
        case .starting: return .starting
        case .failed(let message): return .cannotStart(message)
        case .ready: break
        }
        if case .ready = library.engine {
            return library.programs.isEmpty && shownJobs.isEmpty ? .empty : .library
        }
        if let job = setupJob {
            if job.phase.isActive { return .settingUp(job) }
            if job.phase == .failed, let message = job.message { return .setupFailed(message, .job(job.id)) }
        }
        switch library.engine {
        case .missing(let download, let disk): return .welcome(downloadBytes: download, diskBytes: disk)
        case .broken(let message): return .setupFailed(message, .engine)
        case .ready: return .library
        }
    }

    private var setupJob: JobView? { library.jobs.last { $0.kind == .setup } }

    // MARK: Engine

    func setUpEngine(localArchive: String? = nil) async {
        await perform(.engine) { [self] in
            _ = try await core.setUpEngine(localArchive: localArchive)
            await refresh()
        }
    }

    func setUpEngineFromFile() async {
        if let file = await chooseEngine() { await setUpEngine(localArchive: file) }
    }

    /// A saved copy is a folder.
    func chooseEngine() async -> String? { await choose { await $0.chooseFileOrFolder(message: Strings.Model.chooseEngine) } }

    // MARK: Adding a program

    var canAdd: Bool { phase == .ready && library.isEngineReady && !isTranslocated && !isLeaving }

    /// The choices as a sheet, for keys, the menu bar and messages, which have no menu to open. Not beside a file panel.
    func showWhatToAdd() { if sheet == nil, !isChoosing { sheet = .whatToAdd } }

    func chooseProgramsToAdd(_ kind: AddKind) async {
        add(await choose { await $0.choosePrograms(kind, message: Strings.Model.chooseProgram(kind)) } ?? [])
    }

    /// Files that were dropped, opened from Finder or chosen. Each gets its sheet, one after another.
    func add(_ files: [String]) {
        guard !files.isEmpty else { return }
        // It has shown what to add, and now it is there.
        if sheet == .whatToAdd { sheet = nil }
        for path in files {
            // Often opened again only because the question took a moment to appear.
            guard path != sheet?.file, path != inspection?.path, !waitingFiles.contains(where: { $0.path == path }) else { continue }
            waitingFiles.append(WaitingFile(path: path, isPromised: phase == .ready && !library.isEngineReady))
        }
        showNext()
    }

    func readNextFile() {
        guard canAdd, inspection == nil, !waitingFiles.isEmpty else { return }
        let file = waitingFiles.removeFirst()
        inspection = file
        Task { await inspect(file) }
    }

    private func inspect(_ waiting: WaitingFile) async {
        let file = waiting.path
        // Most files are read at once. Only a slow one shows that it is being read.
        let slow = Task {
            try await Task.sleep(for: .milliseconds(300))
            if inspection == waiting, sheet == nil { sheet = .checking(file: file) }
        }
        defer { slow.cancel() }
        let found: Sheet?
        if let copy = await savesCopy(in: [file]) {
            guard inspection == waiting else { return }
            inspection = nil
            if sheet == .checking(file: file) { sheet = nil }
            return ask(about: copy)
        }
        brought = ("", [])
        do {
            let offer = try await core.inspect(path: file)
            found = offer.componentsOnly ? .components(offer) : .add(offer)
        } catch {
            let message = UiMessage(error)
            found = message.code == "cancelled" ? nil : .unreadable(file: file, message)
        }
        guard inspection == waiting else { return }
        inspection = nil
        if case .add(let offer)? = found, offer.isPlain, waiting.isPromised || offer.asksWhich, sheet == nil || sheet == .checking(file: file) {
            sheet = nil
            await add(offer)
            return showNext()
        }
        if sheet == nil || sheet == .checking(file: file) {
            sheet = found
        } else {
            waitingFiles.insert(waiting, at: 0)
        }
    }

    /// A copy of saves, dropped on the window: the program it is for is known, if it is there.
    private func ask(about copy: SavesCopy) {
        if let program = copy.programs.lazy.compactMap(program).first { return present(.savesBack(program, copy)) }
        let message = UiMessage(
            code: "saves-only", title: Strings.Delete.addFirst(copy.name), body: Strings.Delete.addFirstDetail, actions: [.dismiss], detail: "",
            logPath: nil)
        tell(Failure(message: message, subject: .app, again: nil))
    }

    /// Without the Add sheet: somebody was told that it is added, or the job asks which program it is. That answer opens it too.
    private func add(_ offer: Offer) async {
        await perform(.app) { [self] in
            let job = try await core.install(path: offer.path, bottle: nil, showInstaller: offer.action == .install && !offer.silent)
            if offer.asksWhich { opensWhenDone.insert(job) }
            await follow(job)
        }
    }

    /// Try Again for a file that could not be read.
    func readAgain(_ file: String) {
        waitingFiles.insert(WaitingFile(path: file), at: 0)
        sheet = nil
    }

    /// The answer to a file that cannot be used: another one.
    func chooseInstead() { sheet = .whatToAdd }

    /// The answer to "… is not complete": the file, or what has everything.
    func chooseMissing(for offer: Offer) async {
        let files = await choose { await $0.chooseAnything(message: Strings.Model.chooseMissing(offer.missing)) } ?? []
        guard !files.isEmpty else { return }
        await complete(offer, with: files)
    }

    private func complete(_ offer: Offer, with files: [String]) async {
        // The whole folder has more than what is missing.
        if case .game? = await look(at: files) { return addInstead(files) }
        let all = (brought.path == offer.path ? brought.files : []) + files
        do {
            let new = try await core.inspect(path: offer.path, with: all)
            guard sheet == .add(offer) else { return }
            if new.missing == offer.missing {
                // Files chosen before did fit, so the core has not refused these. Alone it does, and says why.
                _ = try await core.inspect(path: offer.path, with: files)
                return await refuse(files, for: offer)
            }
            brought = (offer.path, all)
            if new.missing.isEmpty { return await accept(new, bottle: nil, showInstaller: false) }
            sheet = .add(new)
        } catch {
            if UiMessage(error).code == "not-in-it" { return await refuse(files, for: offer) }
            report(error, about: .app) { [self] in await complete(offer, with: files) }
        }
    }

    /// They may be the whole program all the same. An archive tells only when it is unpacked.
    private func refuse(_ files: [String], for offer: Offer) async {
        switch await look(at: files) {
        case .game, .app, .installer: addInstead(files)
        case .unknown where files.count == 1: addInstead(files)
        default: tell(Failure(message: Strings.Add.notInIt(offer.missing[0]), subject: .app, again: nil))
        }
    }

    private func addInstead(_ files: [String]) {
        sheet = nil
        add(files)
    }

    /// The answer to "Which program is it for?"
    func accept(components offer: Offer, for program: ProgramView) async {
        sheet = nil
        await perform(.program(program.id)) { [self] in
            await follow(try await core.install(path: offer.path, bottle: program.bottle, showInstaller: false))
        }
    }

    /// The main button of the Add sheet.
    func accept(_ offer: Offer, bottle: String?, showInstaller: Bool) async {
        sheet = nil
        if offer.action == .addSteam, let steam {
            selection = steam.id
            return
        }
        let updated = library.programs.first { $0.bottle == bottle }
        await perform(updated.map { .program($0.id) } ?? .app) { [self] in
            let job = switch offer.action {
            case .install, .open:
                try await core.install(
                    path: offer.path, bottle: bottle, showInstaller: showInstaller, with: brought.path == offer.path ? brought.files : [])
            case .addSteam:
                try await core.addSteam(localInstaller: offer.path)
            }
            if offer.action == .open { opensWhenDone.insert(job) }
            await follow(job)
        }
    }

    /// The main button for a game that may need Steam: the step that leads there.
    func take(_ step: SteamStep) async {
        sheet = nil
        switch step {
        case .add: await addSteam()
        case .install(let app):
            selection = steam?.id
            await perform(steam.map { .program($0.id) } ?? .app) { [self] in
                try await core.openSteam(app: app)
                await refresh()
            }
        case .open(let id):
            guard let program = program(id) else { return }
            await press(.program(program))
        }
    }

    var steam: ProgramView? { library.programs.first { $0.isSteam && !$0.isSteamGame } }

    func addSteam() async {
        if let steam {
            selection = steam.id
            return
        }
        await perform(.app) { [self] in
            await follow(try await core.addSteam(localInstaller: nil))
        }
    }

    // MARK: Settings window

    func loadStorage() async {
        await perform(.settings) { [self] in storage = try await core.storage() }
    }

    func changeSteamFolder() async {
        guard let folder = await choose({ await $0.chooseFolder(message: Strings.Model.chooseSteamFolder) }) else { return }
        await perform(.settings) { [self] in
            try await core.setSteamDir(folder: folder)
            storage = try await core.storage()
        }
    }

    func deleteDownloads() async {
        await perform(.settings) { [self] in
            try await core.deleteDownloads()
            storage = try await core.storage()
        }
    }

    func saveEngineCopy() async {
        guard let folder = await choose({ await $0.chooseFolder(message: Strings.Model.chooseExportFolder) }) else { return }
        await perform(.settings) { [self] in try await core.exportEngine(folder: folder) }
    }

    func reveal(_ path: String) { desktop.reveal(path) }
    func quit() { desktop.quit() }
}
