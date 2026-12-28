import CoreBindings
import Foundation

/// A core made of sample data. It keeps state: what is installed appears, what is opened runs, what is removed is gone.
///
/// A file whose name contains "broken", "failing" or "choose" is refused, fails to install, or asks which program to use.
actor DemoCore: CoreClient {
    nonisolated let events: AsyncStream<CoreEvent>
    private nonisolated let continuation: AsyncStream<CoreEvent>.Continuation
    private let pace: Duration
    private let startupFailure: UiMessage?
    private var state: Library
    private var storageView = Demo.storage
    private var sources: [String: Offer] = [:]
    private var tasks: [String: Task<Void, Never>] = [:]
    private var count = 0

    /// `pace` is the time between two steps of a job.
    init(_ library: Library = Demo.library(), pace: Duration = .milliseconds(250), startupFailure: UiMessage? = nil) {
        (events, continuation) = AsyncStream.makeStream(of: CoreEvent.self)
        state = library
        self.pace = pace
        self.startupFailure = startupFailure
    }

    func startup() async throws {
        if let startupFailure { throw CoreError.Failed(message: startupFailure) }
    }
    func close() async throws {}
    func library() async throws -> Library { state }

    // MARK: Jobs

    func setUpEngine(localArchive: String?) async throws -> String {
        let id = newID("setup")
        run(Demo.job(id, Brand.name, .downloading, kind: .setup), steps: Self.setupSteps) { core in
            core.state.engine = Demo.engine
            return []
        }
        return id
    }

    func look(paths: [String]) async throws -> DropLook {
        guard let first = paths.first, paths.count == 1 else { return .unknown }
        let name = URL(filePath: first).lastPathComponent
        if name.contains("broken") || name.hasSuffix(".dll") { return .unusableFile }
        return name.localizedCaseInsensitiveContains("setup") || name.hasSuffix(".msi") ? .installer : name.hasSuffix(".exe") ? .app : .unknown
    }

    func inspect(path: String, with: [String]) async throws -> Offer {
        let name = URL(filePath: path).deletingPathExtension().lastPathComponent
        if name.contains("broken") {
            throw failure("not-a-windows-file", Demo.notAWindowsFile.title, Demo.notAWindowsFile.body, Demo.notAWindowsFile.actions)
        }
        let isInstaller = path.hasSuffix(".msi") || name.localizedCaseInsensitiveContains("setup")
        var offer = Demo.offer(name, isInstaller ? .install : .open, icon: .archive)
        offer.path = path
        offer.bottles = state.programs.filter { !$0.isSteam && !$0.isSteamGame }.map { BottleChoice(id: $0.bottle, name: $0.name) }
        offer.asksWhich = name.contains("choose")
        offer.componentsOnly = name.contains("redist")
        if name.contains("lone") { offer.missing = ["UnityPlayer.dll", "baselib.dll"] }
        if name.contains("incomplete") { (offer.missing, offer.copiesFolder) = (["rally_core.dll"], "“\(name)” (1.2\u{A0}GB)") }
        if let first = offer.missing.first, !with.isEmpty {
            let brought = Set(with.map(Format.fileName))
            guard !brought.isDisjoint(with: offer.missing) else {
                throw failure("not-in-it", "“\(first)” is not in it", "Look for a download that has this file.", [.dismiss])
            }
            offer.missing.removeAll(where: brought.contains)
        }
        return offer
    }

    func install(path: String, bottle: String?, showInstaller: Bool, with: [String]) async throws -> String {
        let offer = try await inspect(path: path, with: with)
        let id = newID("job")
        sources[id] = offer
        var job = Demo.job(id, offer.title, .waiting, icon: .archive)
        job.installerVisible = showInstaller
        start(job, for: offer, in: bottle)
        return id
    }

    func addSteam(localInstaller: String?) async throws -> String {
        let id = newID("job")
        run(Demo.job(id, "Steam", .downloading, icon: .store), steps: Self.installSteps) { core in
            core.state.programs.append(Demo.steam)
            return [Demo.steam.id]
        }
        return id
    }

    func choosePrograms(job: String, paths: [String]) async throws {
        guard var view = state.jobs.first(where: { $0.id == job }), let offer = sources[job] else { throw notFound(job) }
        view.choices = []
        view.message = nil
        install(offer, as: view, in: nil)
    }

    func answerDrop(job: String, addToProgram: Bool) async throws {
        guard var view = state.jobs.first(where: { $0.id == job }), let program = view.program else { throw notFound(job) }
        view.question = nil
        if addToProgram {
            add(view, to: program)
        } else {
            view.program = nil
            view.work = .installing
            install(sources[job] ?? Demo.offer(view.title, .open), as: view, in: nil)
        }
    }

    /// "open sesame" is right.
    func answerPassword(job: String, password: String) async throws {
        guard var view = state.jobs.first(where: { $0.id == job }), case .password(let archive, _)? = view.question else { throw notFound(job) }
        view.question = password == "open sesame" ? nil : .password(archive: archive, wrong: true)
        if view.question == nil { install(sources[job] ?? Demo.offer(view.title, .open), as: view, in: nil) } else { publish(view) }
    }

    func cancel(job: String) async throws {
        guard var view = state.jobs.first(where: { $0.id == job }) else { throw notFound(job) }
        tasks.removeValue(forKey: job)?.cancel()
        view.phase = .cancelled
        view.canCancel = false
        view.choices = []
        view.question = nil
        publish(view)
    }

    func retry(job: String, with: RetryWith) async throws -> String {
        guard var view = state.jobs.first(where: { $0.id == job }) else { throw notFound(job) }
        tasks.removeValue(forKey: job)?.cancel()
        state.jobs.removeAll { $0.id == job }
        if !state.isEngineReady { return try await setUpEngine(localArchive: nil) }
        view.id = newID("job")
        view.phase = .waiting
        view.message = nil
        view.quietMinutes = 0
        view.canCancel = true
        view.installerVisible = with == .showInstaller
        let offer = sources.removeValue(forKey: job) ?? Demo.offer(view.title, .install)
        sources[view.id] = offer
        // The second attempt works.
        install(offer, as: view, in: nil)
        return view.id
    }

    func dismissJob(job: String) async throws {
        state.jobs.removeAll { $0.id == job }
        continuation.yield(.libraryChanged)
    }

    private struct Step {
        let phase: JobPhase
        let fraction: Double?
        let detail: String
    }

    private static let setupSteps = [
        Step(phase: .downloading, fraction: 0, detail: "0 of 295\u{A0}MB"),
        Step(phase: .downloading, fraction: 0.4, detail: "120 of 295\u{A0}MB"),
        Step(phase: .downloading, fraction: 0.9, detail: "266 of 295\u{A0}MB"),
        Step(phase: .preparing, fraction: nil, detail: "Unpacking"),
        Step(phase: .finishing, fraction: nil, detail: "Testing"),
    ]
    private static let installSteps = [
        Step(phase: .preparing, fraction: nil, detail: ""),
        Step(phase: .installing, fraction: 0.3, detail: ""),
        Step(phase: .installing, fraction: 0.8, detail: ""),
        Step(phase: .finishing, fraction: nil, detail: ""),
    ]

    private func start(_ job: JobView, for offer: Offer, in bottle: String?) {
        if offer.title.contains("choose") {
            var waiting = job
            waiting.phase = .preparing
            waiting.choices = Demo.choices
            publish(waiting)
        } else if offer.title.contains("locked") {
            var waiting = job
            waiting.phase = .preparing
            waiting.question = .password(archive: "\(offer.title).rar", wrong: false)
            publish(waiting)
        } else if offer.title.contains("failing") {
            var failed = job
            failed.phase = .failed
            failed.canCancel = false
            failed.message = Demo.installerFailed(offer.title)
            publish(job)
            tasks[job.id] = Task {
                guard (try? await Task.sleep(for: pace)) != nil else { return }
                publish(failed)
            }
        } else {
            install(offer, as: job, in: bottle)
        }
    }

    private func install(_ offer: Offer, as job: JobView, in bottle: String?) {
        var job = job
        job.program = state.programs.first { $0.bottle == bottle }?.id
        run(job, steps: Self.installSteps) { core in
            if let bottle, let existing = core.state.programs.firstIndex(where: { $0.bottle == bottle }) {
                core.state.programs[existing].canUndoInstall = true
                return [core.state.programs[existing].id]
            }
            let program = Demo.program(core.newID("program"), offer.title, icon: .archive)
            core.state.programs.append(program)
            return [program.id]
        }
    }

    private func run(_ job: JobView, steps: [Step], finish: @escaping @Sendable (isolated DemoCore) -> [String]) {
        publish(job)
        tasks[job.id] = Task {
            var job = job
            for step in steps {
                guard (try? await Task.sleep(for: pace)) != nil else { return }
                job.phase = step.phase
                job.fraction = step.fraction
                job.detail = step.detail
                publish(job)
            }
            job.added = finish(self)
            job.copied = job.kind == .install && sources[job.id]?.action == .open
            job.phase = .done
            job.fraction = 1
            job.canCancel = false
            publish(job)
        }
    }

    /// Adds or replaces a job, and says so.
    func publish(_ job: JobView) {
        if let index = state.jobs.firstIndex(where: { $0.id == job.id }) {
            state.jobs[index] = job
        } else {
            state.jobs.append(job)
        }
        continuation.yield(.job(job: job))
    }

    // MARK: Programs

    func openProgram(program: String) async throws {
        try change(program) { $0.state = .starting }
        tasks[program] = Task {
            guard (try? await Task.sleep(for: pace)) != nil else { return }
            try? change(program) { $0.state = .running }
        }
    }

    func openSteam(app: UInt32?) async throws { try await openProgram(program: Demo.steam.id) }

    func openFile(program: String, file: String, copy: Bool) async throws {
        let view = try find(program)
        guard copy || view.folders.contains(where: { file.hasPrefix($0.path + "/") }) else {
            let folder = URL(filePath: file).deletingLastPathComponent().lastPathComponent
            throw failure(
                "no-access", "\(view.name) cannot see that file", "Open a copy, or let it use the folder “\(folder)”.",
                [.openCopy, .addFolder])
        }
        try await openProgram(program: program)
    }

    // The name of the first file decides, as in `inspect`.
    func dropOn(program: String, paths: [String]) async throws -> DropResult {
        let view = try find(program)
        let name = URL(filePath: paths.first ?? "").lastPathComponent
        if view.isBusy { throw busy(view) }
        if name.contains("unfit") {
            throw failure(
                "wrong-kind-of-file", "“\(name)” does not fit \(view.name)",
                "It was made for 64-bit programs, and \(view.name) is a 32-bit program. Look for the 32-bit version.", [.dismiss])
        }
        if name.contains("unclear") { return .unclear }
        if name.contains("another") { return .newProgram }
        if name.hasSuffix(".txt") {
            try await openFile(program: program, file: paths[0], copy: false)
            return .opened
        }
        if name.hasSuffix(".zip"), name.contains("mod") {
            var job = Demo.job(newID("job"), view.name, .preparing, kind: .addition)
            (job.program, job.work, job.question) = (program, .adding, .unclear(name: name))
            sources[job.id] = Demo.offer(URL(filePath: name).deletingPathExtension().lastPathComponent, .open)
            publish(job)
            return .working(job: job.id)
        }
        return .working(job: try await addTo(program: program, paths: paths))
    }

    func addTo(program: String, paths: [String]) async throws -> String {
        let name = URL(filePath: paths.first ?? "").lastPathComponent
        var job = Demo.job(newID("job"), name, .waiting, kind: .addition)
        job.program = program
        job.work = name.contains("Setup") ? .installing : name.contains("build") ? .updating : .adding
        add(job, to: program)
        return job.id
    }

    private func add(_ job: JobView, to program: String) {
        let work = job.work
        if let name = state.programs.first(where: { $0.id == program })?.name {
            let nothing = job.title.contains("same") ? Demo.nothingNew(name) : job.title.contains("notes") ? Demo.nothingForIt(job.title, name) : nil
            if let nothing {
                publish(job)
                var ended = job
                (ended.phase, ended.canCancel, ended.message) = (.done, false, nothing)
                return publish(ended)
            }
        }
        run(job, steps: Self.installSteps) { core in
            try? core.change(program) {
                switch work {
                case .adding: $0.additions.append(AdditionView(id: job.id, title: job.title, added: 1_798_170_000, files: 1))
                case .updating, .installing: $0.canUndoInstall = true
                }
                if $0.problem?.missing.isEmpty == false { ($0.problem, $0.state) = (nil, .running) }
            }
            return [program]
        }
    }

    func removeAdditions(program: String, ids: [String]) async throws {
        let view = try find(program)
        if view.isBusy { throw busy(view) }
        try change(program) { $0.additions.removeAll { ids.contains($0.id) } }
    }

    func seenNews(program: String) async throws { try change(program) { $0.news = nil } }

    func stop(program: String) async throws {
        let bottle = try find(program).bottle
        for index in state.programs.indices where state.programs[index].bottle == bottle {
            tasks.removeValue(forKey: state.programs[index].id)?.cancel()
            state.programs[index].restartNeeded = false
            state.programs[index].fixing = false
            state.programs[index].notResponding = nil
            state.programs[index].state = .idle
        }
        continuation.yield(.libraryChanged)
    }

    func keepWaiting(program: String) async throws { try change(program) { $0.notResponding = nil } }
    func openAgain(program: String) async throws {
        try await stop(program: program)
        try await openProgram(program: program)
    }

    func acknowledge(program: String) async throws { try change(program) { $0.problem = nil } }
    func rename(program: String, name: String) async throws { try change(program) { $0.name = name } }
    func setShown(program: String, shown: Bool) async throws { try change(program) { $0.shown = shown } }
    func saveSettings(program: String, settings: SettingsView) async throws {
        try change(program) {
            $0.settings = settings
            $0.restartNeeded = $0.isBusy
        }
    }

    func addFolder(program: String, path: String, writable: Bool) async throws {
        try change(program) { view in
            let used = Set(view.folders.map(\.letter))
            guard let letter = "MNOPQRSTUVWXY".map({ "\($0):" }).first(where: { !used.contains($0) }) else { return }
            view.folders.append(FolderView(letter: letter, path: path, writable: writable))
            view.restartNeeded = view.isBusy
        }
    }

    func removeFolder(program: String, letter: String) async throws {
        try change(program) {
            $0.folders.removeAll { $0.letter == letter }
            $0.restartNeeded = $0.isBusy
        }
    }

    func startFiles(program: String) async throws -> [FoundProgram] {
        _ = try find(program)
        return Demo.startFiles
    }

    func setStartFile(program: String, path: String) async throws {
        let name = URL(filePath: path).lastPathComponent
        guard path.hasPrefix("Game/") || path.contains("/drive_c/") else {
            throw failure(
                "setting-refused", "“\(name)” does not belong to this program", "Choose a file in the program’s own folder.", [.dismiss])
        }
        try change(program) { ($0.mainFile, $0.problem) = (path, nil) }
    }

    func addStartFile(program: String, path: String) async throws -> String {
        let view = try find(program)
        var added = Demo.program(newID("program"), URL(filePath: path).lastPathComponent, bottle: view.bottle)
        added.shown = false
        state.programs.append(added)
        continuation.yield(.libraryChanged)
        return added.id
    }

    func setupFiles(program: String) async throws -> [SetupFile] {
        _ = try find(program)
        return Demo.setupFiles
    }

    func runSetupFiles(program: String, paths: [String]) async throws -> String {
        let view = try find(program)
        if view.isBusy { throw busy(view) }
        var job = Demo.job(newID("job"), "Set-up files", .waiting, kind: .addition)
        job.program = program
        run(job, steps: Self.installSteps) { core in
            try? core.change(program) { ($0.problem, $0.state) = (nil, .running) }
            return [program]
        }
        return job.id
    }

    func places(program: String) async throws -> [PlaceView] { Demo.places(of: try find(program)) }

    func duplicate(program: String) async throws {
        var copy = try find(program)
        copy.id = newID("program")
        copy.bottle = "bottle-\(copy.id)"
        copy.name += " 2"
        copy.state = .idle
        state.programs.append(copy)
        continuation.yield(.libraryChanged)
    }

    func undoInstall(program: String) async throws {
        try await stop(program: program)
        try change(program) { $0.canUndoInstall = false }
    }

    /// As the core does it: the present ones become a copy, unless one of the copies is the same.
    func bringEarlierSavesBack(program: String, id: String) async throws {
        let view = try find(program)
        guard view.earlierSaves.contains(where: { $0.id == id }) else { throw notFound(id) }
        try await stop(program: program)
        try? await Task.sleep(for: pace * 4)
        let isKept = view.earlierSaves.contains(where: \.broughtBack)
        for index in state.programs.indices where state.programs[index].bottle == view.bottle {
            var copies = state.programs[index].earlierSaves
            for at in copies.indices { copies[at].broughtBack = copies[at].id == id }
            if !isKept { copies.insert(Demo.laterSaves, at: 0) }
            state.programs[index].earlierSaves = copies
        }
        continuation.yield(.libraryChanged)
    }

    func moveToNewestEngine(program: String) async throws {
        let bottle = try find(program).bottle
        try await stop(program: program)
        try? await Task.sleep(for: pace * 10)
        for index in state.programs.indices where state.programs[index].bottle == bottle { state.programs[index].engineNotice = nil }
        continuation.yield(.libraryChanged)
    }

    func beforeRemove(program: String) async throws -> RemoveOffer {
        try? await Task.sleep(for: pace / 5)
        let view = try find(program)
        if view.name == "Locked" {
            throw failure("no-access", "“Documents” cannot be read", "It is in \(view.filesPath). Allow reading it in Finder, then look again.", [.dismiss])
        }
        return Demo.removeOffer(for: view, in: state.programs)
    }

    func remove(program: String) async throws {
        try? await Task.sleep(for: pace)
        let bottle = try find(program).bottle
        try await stop(program: program)
        state.programs.removeAll { $0.bottle == bottle }
        continuation.yield(.libraryChanged)
    }

    func saveCopy(program: String, folder: String) async throws -> String {
        let view = try find(program)
        if view.isBusy { throw busy(view) }
        return "\(folder)/\(view.name) Saves"
    }

    /// Any folder whose name ends in "Saves".
    func savesCopy(path: String) async throws -> SavesCopy? {
        guard let name = path.split(separator: "/").last, name.hasSuffix(" Saves") else { return nil }
        let program = String(name.dropLast(6))
        return Demo.savesCopy(program, path: path, programs: state.programs.filter { $0.name == program }.map(\.id))
    }

    func bringSavesBack(program: String, path: String) async throws -> SavesBack {
        let view = try find(program)
        if view.isBusy { throw busy(view) }
        return SavesBack(files: 12, setAside: "\(view.filesPath)/Set Aside")
    }

    // MARK: Help and tools

    func nextFix(program: String) async throws -> FixOffer? {
        let tried = try find(program).fixes
        return Demo.fixes.first { !tried.contains($0.title) }
    }

    func applyFix(program: String, fix: String) async throws -> String? {
        guard let title = Demo.fixes.first(where: { $0.id == fix })?.title else { throw notFound(fix) }
        try change(program) { $0.fixes.append(title) }
        return nil
    }

    func undoFixes(program: String) async throws { try change(program) { $0.fixes = [] } }
    func logPath(program: String) async throws -> String? { "/Users/you/Library/Logs/OpenCross/\(program).log" }
    func logToShow(_ log: String) async throws -> String { log }
    func report(program: String) async throws -> String {
        guard let name = state.jobs.first(where: { $0.id == program })?.title ?? state.programs.first(where: { $0.id == program })?.name
        else { throw notFound(program) }
        return Demo.report(name)
    }
    func runTool(program: String, tool: WindowsTool) async throws { _ = try find(program) }

    func runCommand(program: String, command: String) async throws -> String {
        try? await Task.sleep(for: pace)
        return """
             Directory of C:\\

            12/24/2026  09:14    <DIR>          Program Files
            12/24/2026  09:14    <DIR>          users
            12/24/2026  09:14    <DIR>          windows
            """
    }

    func cDrive(program: String) async throws -> String { "/Users/you/Library/Application Support/OpenCross/\(program)/drive_c" }

    // MARK: Settings

    func storage() async throws -> StorageView { storageView }
    func setSteamDir(folder: String) async throws { storageView.steamDir = folder }
    func deleteDownloads() async throws { storageView.downloadsBytes = 0 }
    func exportEngine(folder: String) async throws {}

    func removal() async throws -> RemovalView {
        try? await Task.sleep(for: pace)
        var view = Demo.removal(of: state.programs)
        view.running = state.programs.filter(\.isBusy).map(\.name)
        return view
    }

    func removeEverything(filesToo: Bool, shown: [RemovalItem]) async throws -> [RemovalItem] {
        try? await Task.sleep(for: pace)
        state = Library(engine: Demo.noEngine, programs: [], jobs: [])
        return []
    }

    // MARK: Helpers

    private func newID(_ kind: String) -> String {
        count += 1
        return "\(kind)-\(count)"
    }

    private func find(_ id: String) throws -> ProgramView {
        guard let program = state.programs.first(where: { $0.id == id }) else { throw notFound(id) }
        return program
    }

    private func change(_ id: String, _ body: (inout ProgramView) -> Void) throws {
        guard let index = state.programs.firstIndex(where: { $0.id == id }) else { throw notFound(id) }
        body(&state.programs[index])
        continuation.yield(.libraryChanged)
    }

    private func busy(_ program: ProgramView) -> CoreError {
        failure("bottle-busy", "\(program.name) is running", "It has to stop first. Unsaved work in it will be lost.", [.stopAndContinue, .dismiss])
    }

    private func notFound(_ name: String) -> CoreError {
        failure("not-found", "\(name) is no longer there", "It may have been moved or deleted.", [.removeProgram, .dismiss])
    }

    private func failure(_ code: String, _ title: String, _ body: String, _ actions: [UiAction]) -> CoreError {
        .Failed(message: Demo.message(code, title, body, actions))
    }
}
