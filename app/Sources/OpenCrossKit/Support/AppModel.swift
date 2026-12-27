import CoreBindings
import Foundation
import Observation

/// Everything the views show and every action they offer. Views read it and call its methods; nothing else calls the core.
///
/// The parts: this file holds the state and how it follows the core; `+Setup` the engine, files being added and the
/// Settings window; `+Jobs` running and failed jobs; `+Programs` everything done to a program in the library;
/// `+Home` the cards.
@MainActor @Observable final class AppModel {
    enum Phase: Equatable {
        case starting
        case failed(UiMessage)
        case ready
    }

    /// What a person sees before it is copied.
    struct Report: Equatable {
        /// What it is about.
        let name: String
        let text: String
        /// The sheet it was asked for in.
        var back: Sheet?
    }

    struct Note: Equatable {
        let text: String
        /// The job that has ended without changing anything. Its report can be copied.
        var job: JobView.ID?
        /// Files that could also be a program of their own.
        var files: [String] = []
    }

    enum Sheet: Equatable, Identifiable {
        /// A file is still being read. Becomes `add` in place.
        case checking(file: String)
        case add(Offer)
        /// A file that nothing can be done with, and why.
        case unreadable(file: String, UiMessage)
        case choose(JobView)
        /// Which file of the program starts it?
        case startFile(ProgramView, [FoundProgram])
        /// Which of its files to open once.
        case otherFile(ProgramView, [FoundProgram])
        case setupFiles(ProgramView, [SetupFile])
        /// Does this belong to the program, or is it one of its own?
        case belongs(DroppedOn)
        case password(JobView)
        /// Which program are these Windows components for?
        case components(Offer)
        /// What can be added, in pictures.
        case whatToAdd
        case removeAdditions(ProgramView)
        case access(ProgramView, file: String)
        /// Nil when no fix is left.
        case fix(ProgramView, FixOffer?, FixStage = .offered)
        case delete(ProgramView, DeleteStage = .asked())
        /// A copy of saves that was dropped, and the program they are for.
        case savesBack(ProgramView, SavesCopy)
        case earlierSaves(ProgramView, isWorking: Bool = false)
        case undo(ProgramView)
        case rename(ProgramView)
        case advanced(ProgramView)
        case command(ProgramView)
        indirect case report(Report)

        var id: String {
            switch self {
            case .checking, .add, .unreadable: "add"
            case .choose, .startFile, .otherFile: "choose"
            case .setupFiles: "set-up files"
            case .belongs: "belongs"
            case .password: "password"
            case .components: "components"
            case .whatToAdd: "what to add"
            case .removeAdditions: "remove additions"
            case .access: "access"
            case .fix: "fix"
            case .delete: "delete"
            case .savesBack: "saves back"
            case .earlierSaves: "earlier saves"
            case .undo: "undo"
            case .rename: "rename"
            case .advanced: "advanced"
            case .command: "command"
            case .report: "report"
            }
        }

        /// The file it asks about.
        var file: String? {
            switch self {
            case .checking(let file), .unreadable(let file, _): file
            case .add(let offer), .components(let offer): offer.path
            default: nil
            }
        }
    }

    /// Something that may belong to a program.
    struct DroppedOn: Equatable {
        enum Source: Equatable {
            /// Nothing was done with them yet.
            case files([String])
            /// It has unpacked an archive and waits.
            case job(JobView.ID)
        }

        let program: ProgramView
        /// The name of the file, or of the first one.
        let name: String
        let source: Source
        /// It looks like a program of its own, so that is the answer Return gives.
        var isNew = false
    }

    enum DeleteStage: Equatable {
        /// With the folder that the saves were copied to meanwhile.
        case asked(copy: String? = nil)
        /// It can take a while, and the program is of no use any more.
        case deleting
    }

    enum FixStage: Equatable {
        case offered
        /// The job is there when the fix downloads something.
        case applying(job: JobView.ID?)
        case applied
    }

    // MARK: What the core said

    private(set) var phase = Phase.starting
    /// Always what the core said last, as a whole. Nothing here changes a part of it.
    private(set) var library = Library.nothing
    var storage: StorageView?

    // MARK: What the user is doing

    /// A program or a job, which have unique IDs, or a `HomeTarget`.
    var selection: String? { didSet { detailsChanged(from: showsDetails ? oldValue : nil) } }
    /// Wide cards that show all their programs. Remembered while the app runs.
    var expanded: Set<HomeCard.ID> = []
    /// Those that are tried once more with the newer engine, by what they share.
    var moving: Set<String> = []
    /// Until the core has answered.
    var opening: Set<ProgramView.ID> = []
    /// The main window. Behind others the cards may change their places, so that they are in order when it comes back.
    var isInFront = false {
        didSet { if isInFront != oldValue { order.update(shownLibrary, keepingPlaces: isInFront) } }
    }
    private(set) var order = HomeOrder()
    /// For "Yesterday". Known to the views, so that it is right after midnight as well.
    var today = Date.now
    var search = "" {
        // Return opens what was found first.
        didSet { if search != oldValue, !searchText.isEmpty { selectFirst() } }
    }
    var isSearching = false
    var showsDetails = false { didSet { detailsChanged(from: oldValue ? selection : nil) } }
    var sheet: Sheet? {
        didSet {
            guard sheet == nil else { return noteWasRead(of: sheet) }
            // Closing "Checking…" gives up on that file.
            if case .checking? = oldValue { inspection = nil }
            Task { showNext() }
        }
    }
    /// The alert that is open. Others wait until it is answered.
    var failure: Failure? {
        // In a turn of its own, so that the window sees the first alert end before the next begins.
        didSet { if failure == nil { Task { showNext() } } }
    }
    /// The Settings window shows its own failures while it is open.
    var isSettingsOpen = false
    /// Set from the question in Settings to the end of the app.
    var removal: Removal?
    @ObservationIgnored var agreedToRemove: [RemovalItem] = []
    /// A removal of the files has begun, and nobody knows how many of them are gone.
    @ObservationIgnored var hasDeletedFiles = false
    /// What writes something by itself ends before a removal, and goes on when nothing was removed after all.
    @ObservationIgnored var beforeRemoval: @MainActor () async -> Void = {}
    @ObservationIgnored var afterRefusedRemoval: @MainActor () -> Void = {}
    /// Calls of the core that somebody has asked for and that are not over yet. An update waits for them.
    private(set) var callsUnderWay = 0
    /// An open panel waits for an answer.
    private(set) var isChoosing = false

    /// How far the set-up is as a whole.
    private(set) var setupProgress = SetupFraction()
    /// What was just done to a program, for the word on its card. Gone after a moment.
    var justDone: [ProgramView.ID: JobWork] = [:]
    /// Jobs of a moment ago. Many are over before a ring on the card would be more than a flicker.
    var newWork: Set<JobView.ID> = []

    /// One quiet sentence at the foot of the window. The next thing a person does ends it, and one without buttons goes by itself.
    var note: Note? {
        // The job was kept for its report.
        didSet { if let job = oldValue?.job, job != note?.job { forget(job) } }
    }
    @ObservationIgnored var noteStays = Duration.seconds(12)
    /// What was given to a program, by the job that it became.
    var given: [JobView.ID: [String]] = [:]
    /// Programs copied from a download, until one of them has shown that the copy works.
    var untriedCopies: Set<ProgramView.ID> = []
    /// Of the program whose details are shown. The core has to look for them.
    var places: (program: ProgramView.ID, found: [PlaceView])?

    // MARK: Bookkeeping of the extensions

    /// Files opened before they could be shown: no engine yet, or another sheet is open.
    var waitingFiles: [WaitingFile] = []
    /// The file being read now. Cleared when its result is no longer wanted.
    var inspection: WaitingFile?
    /// Files somebody has chosen for what a program lacks, by the program, until it is added.
    @ObservationIgnored var brought: (path: String, files: [String]) = ("", [])
    /// Jobs the user started with Open: their program opens when they are done.
    var opensWhenDone: Set<JobView.ID> = []
    /// Quiet minutes at which the user last chose Keep Waiting, by job.
    var keptWaiting: [JobView.ID: UInt32] = [:]
    @ObservationIgnored private var laterFailures: [Failure] = []
    @ObservationIgnored private var laterSheets: [Sheet] = []
    /// The last change of each program that still runs.
    @ObservationIgnored private var changes: [ProgramView.ID: Task<Bool, Never>] = [:]

    let core: any CoreClient
    let desktop: any Desktop
    let isTranslocated: Bool

    @ObservationIgnored private var listener: Task<Void, Never>?
    @ObservationIgnored private var reading: Task<Void, any Error>?
    @ObservationIgnored private var nextReading: Task<Void, any Error>?

    init(core: any CoreClient, desktop: any Desktop, isTranslocated: Bool = false) {
        self.core = core
        self.desktop = desktop
        self.isTranslocated = isTranslocated
    }

    // MARK: Following the core

    func start() async {
        guard !isTranslocated else { return }
        phase = .starting
        if listener == nil {
            listener = Task { [weak self, events = core.events] in
                for await event in events { self?.receive(event) }
            }
        }
        do {
            try await core.startup()
            try await read()
        } catch {
            let message = UiMessage(error)
            phase = .failed(message)
            if message.code == "already-running" {
                desktop.activateOtherCopy()
                desktop.quit()
            }
            return
        }
        phase = .ready
        if selection == nil { selectFirst() }
        // From before the app was ended.
        for job in library.jobs where job.kind == .addition && job.phase == .failed { couldNotAdd(job) }
        showNext()
    }

    /// The app is about to end; there is nobody left to tell about a failure.
    func close() async { try? await core.close() }

    /// Reads the library again. When this returns, it shows everything that had happened before the call.
    func refresh() async {
        do {
            try await read()
        } catch {
            guard phase == .ready, !isLeaving else { return }
            report(error, about: .app) { [self] in await refresh() }
        }
    }

    /// One reading at a time, so that a later one is also newer. Calls made during a reading share the one after it.
    private func read() async throws {
        if let nextReading { return try await nextReading.value }
        let task = Task { [previous = reading] in
            _ = await previous?.result
            reading = nextReading
            nextReading = nil
            show(try await core.library())
        }
        nextReading = task
        try await task.value
    }

    private func show(_ new: Library) {
        guard new != library else { return }
        let old = library
        library = new
        if let job = new.jobs.last(where: { $0.kind == .setup }) { setupProgress.update(job) }
        order.update(shownLibrary, keepingPlaces: isInFront)
        // What the first reading finds is not news.
        guard phase == .ready else { return }
        for job in new.jobs { jobChanged(from: old.jobs.first { $0.id == job.id }, to: job) }
        tellAboutCopies(old, new)
        if let selection, !exists(selection) { self.selection = nil }
        if !old.isEngineReady, new.isEngineReady { showNext() }
    }

    /// An event only says that something is new. The library says what, in one piece and never older than what is shown.
    func receive(_ event: CoreEvent) {
        guard !isLeaving else { return }
        Task {
            await refresh()
            if case .problem(let program, _) = event { showProblem(of: program) }
        }
    }

    /// Whoever had the details of a program open has read what they said.
    private func detailsChanged(from before: String?) {
        guard let program = before.flatMap(program), program.news != nil, !(showsDetails && selection == before) else { return }
        Task { await readNews(of: program) }
    }

    private func showProblem(of id: ProgramView.ID) {
        // It may have been opened again in the meantime.
        guard let program = program(id), let problem = program.problem ?? (program.isStalled ? program.notResponding : nil) else { return }
        showDetails(of: id)
        desktop.activate()
        desktop.announce(problem.title)
    }

    /// The report that a line offers is no reason to take the line away.
    private func noteWasRead(of sheet: Sheet?) {
        if case .report? = sheet { return }
        note = nil
    }

    // MARK: Calls that can fail

    /// Runs a call of the core. A failure becomes an alert whose Try Again makes the same call.
    @discardableResult
    func perform(_ subject: Subject, _ work: @escaping @MainActor () async throws -> Void) async -> Bool {
        if let note, note.job.map(Subject.job) != subject { self.note = nil }
        callsUnderWay += 1
        defer { callsUnderWay -= 1 }
        do {
            try await work()
            return true
        } catch {
            report(error, about: subject) { [self] in await perform(subject, work) }
            return false
        }
    }

    /// A call that changes a program, followed by reading the library again. Changes of one program are made in the order the
    /// user made them, and `work` gets the program as the change before has left it.
    @discardableResult
    func change(_ program: ProgramView, _ work: @escaping @MainActor (ProgramView) async throws -> Void) async -> Bool {
        // From here on, not only while its turn has come: a stop before it is over by now.
        callsUnderWay += 1
        defer { callsUnderWay -= 1 }
        let task = Task { [previous = changes[program.id]] in
            _ = await previous?.value
            return await perform(.program(program.id)) { [self] in
                try await work(self.program(program.id) ?? program)
                await refresh()
            }
        }
        changes[program.id] = task
        let done = await task.value
        if changes[program.id] == task { changes[program.id] = nil }
        return done
    }

    func report(_ error: any Error, about subject: Subject, again: @escaping @MainActor () async -> Void) {
        let message = UiMessage(error)
        // The user stopped it. Saying so again helps nobody.
        guard message.code != "cancelled" else { return }
        tell(Failure(message: message, subject: subject, again: again))
    }

    func tell(_ new: Failure) {
        // The same failure of several calls, such as reading the library, is told once.
        guard !(laterFailures + [failure].compactMap(\.self)).contains(where: { $0.message == new.message && $0.subject == new.subject })
        else { return }
        laterFailures.append(new)
        showNext()
    }

    // MARK: One question at a time

    /// Opens a sheet that comes from the core, or after waiting for it. Another one may be open by now, and stays.
    func present(_ new: Sheet) {
        laterSheets.append(new)
        showNext()
    }

    /// Nobody waits for the answer to this question any more.
    func withdrawChoice(for job: JobView.ID) {
        func asks(_ sheet: Sheet?) -> Bool {
            switch sheet {
            case .choose(let asking), .password(let asking): asking.id == job
            case .belongs(let dropped): dropped.source == .job(job)
            default: false
            }
        }
        laterSheets.removeAll(where: asks)
        if asks(sheet) { sheet = nil }
    }

    func showNext() {
        guard failure == nil else { return }
        if !laterFailures.isEmpty {
            failure = laterFailures.removeFirst()
        } else if sheet == nil {
            if laterSheets.isEmpty { readNextFile() } else { sheet = laterSheets.removeFirst() }
        }
    }

    /// Nil when nothing was chosen, or when another panel is still open.
    func choose<T>(_ ask: @MainActor (any Desktop) async -> T?) async -> T? {
        guard !isChoosing else { return nil }
        isChoosing = true
        defer { isChoosing = false }
        return await ask(desktop)
    }
}
