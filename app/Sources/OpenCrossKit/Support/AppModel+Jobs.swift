import CoreBindings

extension AppModel {
    func job(_ id: JobView.ID) -> JobView? { library.jobs.first { $0.id == id } }

    var shownJobs: [JobView] { library.jobs.filter(\.hasCard) }

    var runningJobs: [JobView] { library.jobs.filter(\.phase.isActive) }

    /// Those that somebody waits for.
    var awaitedJobs: [JobView] { runningJobs.filter { !$0.isEngineUpdate || !library.isEngineReady } }

    /// The newer engine that comes while the programs go on with the present one, or why it did not come.
    var engineUpdate: JobView? {
        guard library.isEngineReady else { return nil }
        return library.jobs.last { $0.isEngineUpdate && ($0.phase.isActive || $0.phase == .failed && $0.message != nil) }
    }

    /// For the Dock icon: the average of the jobs that know how far they are.
    var overallProgress: Double? {
        let fractions = awaitedJobs.compactMap { job in
            guard job.kind == .setup else { return job.fraction }
            return setupProgress.fraction > 0 ? setupProgress.fraction : nil
        }
        return fractions.isEmpty ? nil : fractions.reduce(0, +) / Double(fractions.count)
    }

    // MARK: Following a job

    /// Selects a job that was just started. A short one can be over before its ID arrives here.
    func follow(_ id: JobView.ID) async {
        await refresh()
        // The engine has no card.
        guard let job = job(id), job.kind != .setup else { return }
        selection = target(of: job)
        if job.phase == .done {
            finished(job)
        } else if !shownJobs.contains(job), selection == id {
            selection = nil
        }
    }

    func jobChanged(from before: JobView?, to job: JobView) {
        // The installer did something since the user chose to wait, so the minutes count from the start again.
        if job.quietMinutes < keptWaiting[job.id] ?? 0 { keptWaiting[job.id] = nil }
        guard before?.phase != job.phase || before?.choices != job.choices || before?.question != job.question else { return }
        if job.isEngineUpdate, library.isEngineReady {
            // A line at the foot of the window says the rest.
            if job.phase == .failed, let message = job.message { desktop.announce(Strings.Shell.updateFailed(message)) }
            return
        }
        let program = program(changedBy: job)
        if before == nil, job.phase.isActive {
            if program != nil { workBegan(job) }
            // While it opens nobody has asked for anything else.
            if program?.fixing != true { desktop.announce(Strings.Model.started(job, on: program?.name)) }
        }
        if !job.phase.isActive { ended(job) }
        switch job.phase {
        case .done:
            finished(job)
            if job.changedNothing, let message = job.message { return say(message.body, about: job) }
            given[job.id] = nil
            if let program {
                workEnded(job, on: program)
                if !program.fixing { tell(Strings.Model.done(job.work, on: program.name), body: "") }
            } else {
                tell(Strings.Model.ready(job.title), body: job.kind == .install ? Strings.Model.readyBody : "")
            }
            if job.copied, !desktop.hasToldAboutCopies { untriedCopies.formUnion(job.added) }
            if let note = job.message { tell(Failure(message: note, subject: .job(job.id), again: nil)) }
        case .failed:
            given[job.id] = nil
            if job.kind == .addition { return couldNotAdd(job) }
            if job.kind != .setup {
                selection = target(of: job)
                showsDetails = true
            }
            tell(program == nil ? Strings.Model.failed(job.title) : job.message?.title ?? "", body: program == nil ? job.message?.title ?? "" : "")
        case .cancelled:
            opensWhenDone.remove(job.id)
            given[job.id] = nil
        case .waiting, .downloading, .preparing, .installing, .finishing:
            if let question = question(of: job) { present(question) }
        }
    }

    /// The program is as it was before, so its card says nothing. The job ends with the answer.
    func couldNotAdd(_ job: JobView) {
        guard let message = job.message else { return }
        tell(Failure(message: message, subject: .job(job.id), again: { [self] in await retry(job, with: .same) }))
        tell(message.title, body: "")
    }

    /// Once in the life of the app, and only when the copy was opened and nothing was wrong with it: before that somebody could
    /// delete the only download that is any good.
    func tellAboutCopies(_ old: Library, _ new: Library) {
        guard !untriedCopies.isEmpty else { return }
        let worked = new.programs.first { program in
            guard untriedCopies.contains(program.id), let before = old.programs.first(where: { $0.id == program.id }) else { return false }
            return before.state == .running && before.notResponding == nil && program.state == .idle && program.problem == nil
        }
        guard let worked else { return }
        untriedCopies = []
        desktop.hasToldAboutCopies = true
        let words = Strings.Home.copied(worked.name)
        note = Note(text: words)
        desktop.announce(words)
    }

    /// Nothing went wrong and nothing has changed, so one line is enough.
    private func say(_ words: String, about job: JobView) {
        note = Note(text: words, job: job.id)
        tell(words, body: "")
        offerAsProgram(job.id)
    }

    /// A short job can be over before its ID arrives here, so the files or the line may come first.
    func gave(_ files: [String], to job: JobView.ID) {
        given[job] = files
        offerAsProgram(job)
    }

    private func offerAsProgram(_ id: JobView.ID) {
        guard note?.job == id, let files = given[id], let job = job(id) else { return }
        Task {
            if await couldBeProgram(files, besides: job), note?.job == id { note?.files = files }
        }
    }

    /// An archive tells only when it is unpacked. With files of the program in it, it could be the program once more.
    private func couldBeProgram(_ files: [String], besides job: JobView) async -> Bool {
        switch await look(at: files) {
        case .game, .app: true
        case .unknown: files.count == 1 && job.message?.code != "nothing-for-it"
        default: false
        }
    }

    func addAsProgram(_ said: Note) {
        note = nil
        add(said.files)
    }

    /// Of a line that is gone.
    func forget(_ job: JobView.ID) {
        given[job] = nil
        Task {
            try? await core.dismissJob(job: job)
            await refresh()
        }
    }

    /// The sheet for what a job waits to hear.
    private func question(of job: JobView) -> Sheet? {
        guard job.needsAnswer else { return nil }
        switch job.question {
        case nil: return .choose(job)
        case .password: return .password(job)
        case .unclear(let name), .newProgram(let name):
            guard let program = job.program.flatMap(program) else { return nil }
            let isNew = if case .newProgram? = job.question { true } else { false }
            return .belongs(DroppedOn(program: program, name: name, source: .job(job.id), isNew: isNew))
        }
    }

    private func ended(_ job: JobView) {
        keptWaiting[job.id] = nil
        fixJobEnded(job)
        withdrawChoice(for: job.id)
    }

    /// The job has become its program.
    private func finished(_ job: JobView) {
        if selection == job.id { selection = job.added.first ?? job.program }
        guard opensWhenDone.remove(job.id) != nil, let program = job.added.first.flatMap(program) else { return }
        Task { await open(program) }
    }

    func fixJobEnded(_ job: JobView) {
        guard case .fix(let program, let fix, .applying(job: job.id))? = sheet else { return }
        // When it failed, the job's card and details say what went wrong.
        sheet = job.phase == .failed ? nil : .fix(program, fix, job.phase == .done ? .applied : .offered)
    }

    private func tell(_ title: String, body: String) {
        desktop.announce(title)
        if !desktop.isActive { desktop.notify(title: title, body: body) }
    }

    // MARK: Actions

    func cancel(_ job: JobView) async {
        await perform(.job(job.id)) { [self] in
            try await core.cancel(job: job.id)
            await refresh()
        }
    }

    func dismiss(_ job: JobView) async {
        await perform(.job(job.id)) { [self] in
            try await core.dismissJob(job: job.id)
            opensWhenDone.remove(job.id)
            await refresh()
        }
    }

    func retry(_ job: JobView, with: RetryWith) async {
        await perform(.job(job.id)) { [self] in
            let new = try await core.retry(job: job.id, with: with)
            if opensWhenDone.remove(job.id) != nil { opensWhenDone.insert(new) }
            await follow(new)
        }
    }

    /// "Which one starts it?"
    func choose(_ program: FoundProgram, for job: JobView) async {
        sheet = nil
        await perform(.job(job.id)) { [self] in
            try await core.choosePrograms(job: job.id, paths: [program.path])
            await refresh()
        }
    }

    /// Closing that question ends a job that waits for the answer. A failed job stays as it was.
    func cancelChoice(for job: JobView) async {
        sheet = nil
        if job.needsAnswer { await cancel(job) }
    }

    /// What the button of its card does: answer the question, or show what happened.
    func attend(to job: JobView) {
        selection = target(of: job)
        if let question = question(of: job) { sheet = question } else { showsDetails = true }
    }

    // MARK: A silent installer that seems to stand still

    static let quietLimit: UInt32 = 10

    func seemsStuck(_ job: JobView) -> Bool {
        job.phase == .installing && !job.installerVisible
            && job.quietMinutes >= (keptWaiting[job.id] ?? 0) + Self.quietLimit
    }

    func keepWaiting(_ job: JobView) { keptWaiting[job.id] = job.quietMinutes }

    /// Cancels and starts again with the installer's windows.
    func showInstaller(_ job: JobView) async { await retry(job, with: .showInstaller) }
}
