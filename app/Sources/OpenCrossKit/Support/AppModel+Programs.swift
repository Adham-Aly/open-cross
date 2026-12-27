import CoreBindings
import Foundation

/// One entry of a card's menu, the Program menu and the accessibility actions, so that all three agree.
enum ProgramCommand: CaseIterable {
    case open, stop, openFile, showFiles, tryFix, rename, addTo, undoInstall, earlierSaves, advanced, hide, delete
}

extension AppModel {
    func program(_ id: ProgramView.ID) -> ProgramView? { library.programs.first { $0.id == id } }

    var selectedProgram: ProgramView? { selection.flatMap(program) }

    // MARK: Programs that belong together

    /// Shortcuts of the same installation that are hidden.
    func hiddenPrograms(besides program: ProgramView) -> [ProgramView] {
        library.programs.filter { $0.bottle == program.bottle && $0.id != program.id && !$0.shown }
    }

    /// What goes away together with this program.
    func otherPrograms(deletedWith program: ProgramView) -> [ProgramView] {
        library.programs.filter { $0.bottle == program.bottle && $0.id != program.id }
    }

    /// Open programs that share its Windows, itself among them. Whatever stops one stops them all.
    func openPrograms(with program: ProgramView) -> [ProgramView] {
        library.programs.filter { $0.bottle == program.bottle && $0.isBusy }
    }

    // MARK: Commands

    func canRun(_ command: ProgramCommand, on program: ProgramView) -> Bool {
        if program.isFromNewer { return [.showFiles, .delete].contains(command) }
        return switch command {
        case .open: !program.isBusy && !isMoving(program)
        case .stop: program.isBusy
        case .openFile, .addTo: !program.isSteam && !program.isSteamGame
        case .showFiles, .rename, .advanced, .delete: true
        // The sheet also takes back what was tried, or what the app found by itself.
        case .tryFix: program.canFix || !program.fixes.isEmpty
        case .undoInstall: program.canUndoInstall
        case .earlierSaves: !program.earlierSaves.isEmpty
        case .hide: program.shown && otherPrograms(deletedWith: program).contains(where: \.shown)
        }
    }

    func run(_ command: ProgramCommand, on program: ProgramView) async {
        switch command {
        case .open: await open(program)
        case .stop: await stop(program)
        case .openFile: await openFile(with: program)
        case .showFiles: showFiles(of: program)
        case .tryFix: await beginFix(program)
        case .rename: sheet = .rename(program)
        case .addTo: await chooseSomething(for: program)
        case .undoInstall: sheet = .undo(program)
        case .earlierSaves: sheet = .earlierSaves(program)
        case .advanced: sheet = .advanced(program)
        case .hide: await setShown(program, false)
        case .delete: await askToDelete(program)
        }
    }

    // MARK: Open and stop

    /// Also brings a running program forward.
    func open(_ program: ProgramView) async {
        guard !isMoving(program), opening.insert(program.id).inserted else { return }
        defer { opening.remove(program.id) }
        await perform(.program(program.id)) { [self] in
            try await core.openProgram(program: program.id)
            await refresh()
        }
    }

    func openFile(with program: ProgramView) async {
        guard let file = await choose({ await $0.chooseFile(message: Strings.Model.chooseDocument(program.name)) }) else { return }
        await open(file, with: program)
    }

    func open(_ file: String, with program: ProgramView) async {
        await perform(.program(program.id)) { [self] in
            do {
                try await core.openFile(program: program.id, file: file, copy: false)
            } catch CoreError.Failed(let message) where message.code == "no-access" {
                present(.access(program, file: file))
            }
            await refresh()
        }
    }

    func openCopy(of file: String, with program: ProgramView) async {
        sheet = nil
        await perform(.program(program.id)) { [self] in
            try await core.openFile(program: program.id, file: file, copy: true)
            await refresh()
        }
    }

    /// Lets the program use the file's folder, then opens the file. A running program sees the folder after a restart only.
    func addFolder(of file: String, writable: Bool, to program: ProgramView) async {
        sheet = nil
        let folder = SharedFolder(path: Format.folder(of: file), writable: writable)
        guard await add(folder, to: program) else { return }
        if !openPrograms(with: program).isEmpty {
            guard await stop(program) else { return }
        }
        await open(file, with: program)
    }

    @discardableResult
    func stop(_ program: ProgramView) async -> Bool {
        await perform(.program(program.id)) { [self] in
            try await core.stop(program: program.id)
            await refresh()
        }
    }

    /// Its start does not go on, and the person waits all the same. The core asks again when it goes on and stops once more.
    func keepWaiting(for program: ProgramView) async {
        await change(program) { [self] in try await core.keepWaiting(program: $0.id) }
    }

    /// Closes it first, which can take a while.
    func openAgain(_ program: ProgramView) async {
        guard opening.insert(program.id).inserted else { return }
        defer { opening.remove(program.id) }
        await perform(.program(program.id)) { [self] in
            try await core.openAgain(program: program.id)
            await refresh()
        }
    }

    /// For a change that a running program does not see.
    func restart(_ program: ProgramView) async {
        if await stop(program) { await open(program) }
    }

    /// "Paint needs to restart", when it does. Says what is lost, and which other programs close with it.
    func askToRestart(_ program: ProgramView) {
        guard self.program(program.id)?.restartNeeded == true else { return }
        let open = openPrograms(with: program)
        let closes = open.contains { $0.id != program.id } ? open.map(\.name) : nil
        let message = UiMessage(
            code: "restart", title: Strings.Model.restartTitle(program.name), body: Strings.Model.restartDetail(closing: closes),
            actions: [.stopAndContinue, .dismiss], detail: "", logPath: nil)
        tell(Failure(
            message: message, subject: .program(program.id), again: { [self] in await self.open(program) },
            titles: [.stopAndContinue: Strings.Common.restartNow, .dismiss: Strings.Model.later]))
    }

    func acknowledge(_ program: ProgramView) async {
        await change(program) { [self] in try await core.acknowledge(program: $0.id) }
    }

    // MARK: Changes

    func rename(_ program: ProgramView, to name: String) async {
        sheet = nil
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty else { return }
        await change(program) { [self] in
            if name != $0.name { try await core.rename(program: $0.id, name: name) }
        }
    }

    func setShown(_ program: ProgramView, _ shown: Bool) async {
        let done = await change(program) { [self] in try await core.setShown(program: $0.id, shown: shown) }
        if done, !shown, selection == program.id { selection = nil }
    }

    /// The main button of the Advanced sheet, which stays open while the core refuses something in it.
    func save(_ settings: SettingsView, for program: ProgramView) async {
        await change(program) { [self] in
            if settings != $0.settings { try await core.saveSettings(program: $0.id, settings: settings) }
            if case .advanced? = sheet { sheet = nil }
        }
    }

    func setHighResolution(_ on: Bool, for program: ProgramView) async {
        await change(program) { [self] in
            var settings = $0.settings
            settings.highResolution = on
            if settings != $0.settings { try await core.saveSettings(program: $0.id, settings: settings) }
        }
    }

    func addFolder(to program: ProgramView) async {
        let message = Strings.Model.chooseSharedFolder(program.name)
        guard let folder = await choose({ await $0.chooseSharedFolder(message: message) }), await add(folder, to: program) else { return }
        askToRestart(program)
    }

    private func add(_ folder: SharedFolder, to program: ProgramView) async -> Bool {
        await change(program) { [self] in
            try await core.addFolder(program: $0.id, path: folder.path, writable: folder.writable)
        }
    }

    func remove(_ folder: FolderView, from program: ProgramView) async {
        let done = await change(program) { [self] in try await core.removeFolder(program: $0.id, letter: folder.letter) }
        if done { askToRestart(program) }
    }

    @discardableResult
    func duplicate(_ program: ProgramView) async -> Bool {
        await change(program) { [self] in try await core.duplicate(program: $0.id) }
    }

    func undoInstall(of program: ProgramView) async {
        sheet = nil
        await change(program) { [self] in try await core.undoInstall(program: $0.id) }
    }

    // MARK: One that stays with the engine from before an update

    func isMoving(_ program: ProgramView) -> Bool { moving.contains(program.bottle) }

    /// Try Again. What is open has to close, so that is asked first.
    func moveToNewestEngine(_ program: ProgramView) async {
        guard !isMoving(program) else { return }
        let again: @MainActor () async -> Void = { [self] in
            if let program = self.program(program.id) { await moveToNewestEngine(program) }
        }
        let open = openPrograms(with: program)
        guard open.isEmpty else {
            let message = UiMessage(
                code: "close-first", title: Strings.Model.closeFirstTitle(program.name), body: Strings.Program.closedFirst(open.map(\.name)),
                actions: [.stopAndContinue, .dismiss], detail: "", logPath: nil)
            return tell(Failure(
                message: message, subject: .program(program.id), again: again,
                titles: [.stopAndContinue: Strings.Model.closeAndRetry, .dismiss: Strings.Common.cancel]))
        }
        moving.insert(program.bottle)
        defer { moving.remove(program.bottle) }
        await change(program) { [self] in
            do {
                try await core.moveToNewestEngine(program: $0.id)
                await refresh()
                guard let now = self.program($0.id), now.engineNotice == nil else { return }
                let words = Strings.Program.moved(now.name)
                note = Note(text: words)
                desktop.announce(words)
            } catch {
                await refresh()
                // It says the same in the words of the details, which also say that nothing was changed.
                let notice = self.program($0.id)?.engineNotice
                let failure = UiMessage(error)
                guard failure.code != "cancelled" else { return }
                tell(Failure(message: notice?.code == failure.code ? notice ?? failure : failure, subject: .program($0.id), again: again))
            }
        }
    }

    /// Steam deletes its games itself, and asks. Everything else gets our sheet.
    func askToDelete(_ program: ProgramView) async {
        if program.isSteamGame {
            await change(program) { [self] in try await core.remove(program: $0.id) }
        } else {
            sheet = .delete(program)
        }
    }

    enum DeleteLook: Equatable {
        case found(RemoveOffer)
        case failed(UiMessage)
    }

    /// What there is of it.
    func beforeDelete(_ program: ProgramView) async -> DeleteLook {
        do { return .found(try await core.beforeRemove(program: program.id)) } catch { return .failed(UiMessage(error)) }
    }

    func delete(_ program: ProgramView) async {
        sheet = .delete(program, .deleting)
        let done = await change(program) { [self] in try await core.remove(program: $0.id) }
        if case .delete(let shown, .deleting)? = sheet, shown.id == program.id { sheet = nil }
        guard done else { return }
        // It may say that the original of this very program is not needed any more.
        note = nil
        desktop.announce(Strings.Delete.deleted(program.name))
    }

    // MARK: A copy of the saves

    /// For somebody who deletes a program and may come back to it.
    func copySaves(of program: ProgramView) async {
        let message = Strings.Delete.chooseFolder(program.name)
        guard let folder = await choose({ await $0.chooseFolder(message: message) }) else { return }
        await perform(.program(program.id)) { [self] in
            let copy = try await core.saveCopy(program: program.id, folder: folder)
            desktop.announce(Strings.Delete.copied(Format.fileName(copy)))
            if case .delete(let shown, .asked)? = sheet, shown.id == program.id { sheet = .delete(program, .asked(copy: copy)) }
        }
    }

    /// What was dropped may be a copy of saves. Then that is what is asked about. Nil when it is something else.
    func savesCopy(in files: [String]) async -> SavesCopy? {
        guard files.count == 1, let folder = files.first else { return nil }
        return try? await core.savesCopy(path: folder)
    }

    func bringBack(_ copy: SavesCopy, to program: ProgramView) async {
        sheet = nil
        // It names what is open and will be closed first.
        if !openPrograms(with: program).isEmpty { guard await stop(program) else { return } }
        await change(program) { [self] in
            let back = try await core.bringSavesBack(program: $0.id, path: copy.path)
            let words = Strings.Delete.back($0.name, setAside: back.setAside != nil)
            note = Note(text: words)
            desktop.announce(words)
        }
    }

    // MARK: Saves from before an update

    func bringEarlierSavesBack(_ copy: EarlierSaves, to program: ProgramView) async {
        sheet = .earlierSaves(program, isWorking: true)
        await change(program) { [self] in
            @MainActor func close() { if case .earlierSaves(_, isWorking: true)? = sheet { sheet = nil } }
            do {
                try await core.bringEarlierSavesBack(program: $0.id, id: copy.id)
                await refresh()
                close()
                let words = Strings.EarlierSaves.done($0.name, copy, at: Format.dayAndTime(copy.from))
                note = Note(text: words)
                desktop.announce(words)
            } catch {
                close()
                var message = UiMessage(error)
                guard message.code != "cancelled" else { return }
                // These say themselves that it did not even begin.
                if !["bottle-busy", "bottle-changing", "did-not-stop", "settings-not-saved"].contains(message.code) {
                    message.body = Strings.EarlierSaves.notDoneDetail(message)
                    message.title = Strings.EarlierSaves.notDone
                }
                tell(Failure(message: message, subject: .program($0.id), again: { [self] in await bringEarlierSavesBack(copy, to: program) }))
            }
        }
    }

    // MARK: The file that starts it

    func askForStartFile(of program: ProgramView) async {
        await perform(.program(program.id)) { [self] in
            present(.startFile(program, try await core.startFiles(program: program.id)))
        }
    }

    func start(_ program: ProgramView, with file: String) async {
        sheet = nil
        let isAnswer = self.program(program.id)?.problem?.actions.contains(.chooseProgram) == true
        let done = await change(program) { [self] in try await core.setStartFile(program: $0.id, path: file) }
        // Chosen because the other one was of no use: the person is still waiting for the program.
        if done, isAnswer { await open(program) }
    }

    /// A tool or a second program that came with it.
    func askForOtherFile(of program: ProgramView) async {
        await perform(.program(program.id)) { [self] in
            present(.otherFile(program, try await core.startFiles(program: program.id)))
        }
    }

    func open(_ file: String, of program: ProgramView) async {
        sheet = nil
        await perform(.program(program.id)) { [self] in
            try await core.openProgram(program: try await core.addStartFile(program: program.id, path: file))
            await refresh()
        }
    }

    /// One that is not in the list.
    func chooseStartFile(of program: ProgramView) async {
        let folder = try? await core.places(program: program.id).first { $0.kind == .ownFolder }?.path
        let message = Strings.Model.chooseStartFile(program.name)
        if let file = await choose({ await $0.chooseProgramFile(message: message, in: folder) }) { await start(program, with: file) }
    }

    // MARK: What came with it to be run once

    func askForSetupFiles(of program: ProgramView) async {
        await perform(.program(program.id)) { [self] in
            present(.setupFiles(program, try await core.setupFiles(program: program.id)))
        }
    }

    /// Then it opens again.
    func run(_ setupFiles: [String], for program: ProgramView) async {
        sheet = nil
        if !openPrograms(with: program).isEmpty { guard await stop(program) else { return } }
        await perform(.program(program.id)) { [self] in
            await follow(try await core.runSetupFiles(program: program.id, paths: setupFiles))
        }
    }

    // MARK: Try a Fix

    /// Shows the next fix, or that there is none left.
    func beginFix(_ program: ProgramView) async {
        await perform(.program(program.id)) { [self] in
            let next = try await core.nextFix(program: program.id)
            present(.fix(self.program(program.id) ?? program, next))
        }
    }

    func apply(_ fix: FixOffer, to program: ProgramView) async {
        await perform(.program(program.id)) { [self] in
            showFix(fix, of: program, .applying(job: nil))
            do {
                let id = try await core.applyFix(program: program.id, fix: fix.id)
                showFix(fix, of: program, id == nil ? .applied : .applying(job: id))
                await refresh()
                // A short job can end before its ID arrives here.
                if let job = id.flatMap(job), !job.phase.isActive { fixJobEnded(job) }
            } catch {
                showFix(fix, of: program, .offered)
                throw error
            }
        }
    }

    /// Turns the open sheet into its next stage, unless the user has closed it.
    private func showFix(_ fix: FixOffer?, of program: ProgramView, _ stage: FixStage) {
        guard case .fix(let shown, _, _)? = sheet, shown.id == program.id else { return }
        sheet = .fix(self.program(program.id) ?? shown, fix, stage)
    }

    func undoFixes(of program: ProgramView) async {
        await perform(.program(program.id)) { [self] in
            try await core.undoFixes(program: program.id)
            await refresh()
            showFix(try await core.nextFix(program: program.id), of: program, .offered)
        }
    }

    // MARK: Files, log, report

    /// Finds where its files and saves are. Without them there is still Show Files.
    func findPlaces(of program: ProgramView) async {
        guard let found = try? await core.places(program: program.id) else { return }
        places = (program.id, found)
    }

    /// The program's own Documents, Downloads and Saved Games.
    func showFiles(of program: ProgramView) { desktop.reveal(program.filesPath) }

    func show(_ place: PlaceView, of program: ProgramView) async {
        if place.kind == .registry { await run(.registry, in: program) } else { desktop.reveal(place.path) }
    }

    func showLauncher(of program: ProgramView) {
        if let path = program.launcherPath { desktop.reveal(path) }
    }

    func showCDrive(of program: ProgramView) async {
        await perform(.program(program.id)) { [self] in desktop.reveal(try await core.cDrive(program: program.id)) }
    }

    func showLog(of subject: Subject) async {
        guard let id = subject.id else { return }
        await perform(subject) { [self] in
            guard let path = try await core.logPath(program: id) else {
                throw CoreError.Failed(message: Strings.Model.noLog)
            }
            desktop.openLog(path)
        }
    }

    /// Nothing is copied before the person has seen it.
    func showReport(of subject: Subject) async {
        let name: String? =
            switch subject {
            case .job(let id): job(id)?.title
            case .program(let id): program(id)?.name
            case .engine, .app, .settings: nil
            }
        guard let id = subject.id, let name else { return }
        let before = sheet
        await perform(subject) { [self] in
            let report = Report(name: name, text: try await core.report(program: id), back: before)
            if before != nil, sheet == before { sheet = .report(report) } else { present(.report(report)) }
        }
    }

    /// The core writes the others. Here there may be none.
    func showReport(ofFailedStart message: UiMessage) {
        let mac = ProcessInfo.processInfo.operatingSystemVersionString
        present(.report(Report(name: Brand.name, text: Format.withoutNames(Strings.Report.failedStart(message, mac: mac)))))
    }

    func copy(_ report: Report) {
        desktop.copy(report.text)
        note = Note(text: Strings.Report.copied)
        desktop.announce(Strings.Report.copied)
        sheet = report.back
    }

    // MARK: Windows tools

    func run(_ tool: WindowsTool, in program: ProgramView) async {
        await perform(.program(program.id)) { [self] in
            try await core.runTool(program: program.id, tool: tool)
            await refresh()
        }
    }

    /// The output, once the command has ended. Nil when it could not run; the alert says why.
    func run(command: String, in program: ProgramView) async -> String? {
        var output: String?
        await perform(.program(program.id)) { [self] in
            output = try await core.runCommand(program: program.id, command: command)
        }
        return output
    }
}
