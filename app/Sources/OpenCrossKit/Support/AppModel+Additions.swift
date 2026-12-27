import CoreBindings

/// Files, updates and installers for a program that is there already, and what became of them.
extension AppModel {
    /// For the words while something is held over the window. Nil when it cannot be told; letting go tells.
    func look(at files: [String]) async -> DropLook? { try? await core.look(paths: files) }

    // MARK: Giving a program something

    /// What was dropped on a program or chosen for it. The core finds out what it is; most of the time nothing is asked.
    func give(_ files: [String], to program: ProgramView) async {
        guard let first = files.first else { return }
        if let copy = await savesCopy(in: files) { return present(.savesBack(program, copy)) }
        await perform(.program(program.id)) { [self] in
            do {
                switch try await core.dropOn(program: program.id, paths: files) {
                case .working(let job):
                    gave(files, to: job)
                    await follow(job)
                case .opened: await refresh()
                case .newProgram: add(files)
                case .unclear:
                    if self.program(program.id)?.problem?.missing.isEmpty == false {
                        // It cannot start without a file, and these were brought for that.
                        await follow(try await addTo(program.id, files))
                    } else {
                        present(.belongs(DroppedOn(program: program, name: Format.fileName(first), source: .files(files))))
                    }
                }
            } catch CoreError.Failed(let message) where message.code == "no-access" && files.count == 1 {
                present(.access(program, file: first))
            }
        }
    }

    private func addTo(_ program: ProgramView.ID, _ files: [String]) async throws -> JobView.ID {
        let job = try await core.addTo(program: program, paths: files)
        gave(files, to: job)
        return job
    }

    func chooseSomething(for program: ProgramView) async {
        await give(await choose { await $0.chooseAnything(message: Strings.Model.chooseAddition(for: program.name)) } ?? [], to: program)
    }

    /// "Add “Tools” to Textsmith?"
    func answer(_ dropped: DroppedOn, belongs: Bool) async {
        sheet = nil
        switch dropped.source {
        case .files(let files):
            guard belongs else { return add(files) }
            await perform(.program(dropped.program.id)) { [self] in
                await follow(try await addTo(dropped.program.id, files))
            }
        case .job(let job):
            await perform(.job(job)) { [self] in
                try await core.answerDrop(job: job, addToProgram: belongs)
                await follow(job)
            }
        }
    }

    /// Closing the question. A job that waits for the answer ends, and everything is as it was.
    func leaveOpen(_ dropped: DroppedOn) async {
        sheet = nil
        if case .job(let id) = dropped.source, let job = job(id) { await cancel(job) }
    }

    func answer(password: String, for job: JobView) async {
        sheet = nil
        await perform(.job(job.id)) { [self] in
            try await core.answerPassword(job: job.id, password: password)
            await refresh()
        }
    }

    func removeAdditions(_ ids: [AdditionView.ID], from program: ProgramView) async {
        sheet = nil
        // It names what is open and will be closed first.
        if !openPrograms(with: program).isEmpty { guard await stop(program) else { return } }
        await change(program) { [self] in try await core.removeAdditions(program: $0.id, ids: ids) }
    }

    // MARK: Something changed by itself

    func readNews(of program: ProgramView) async {
        await change(program) { [self] in if $0.news != nil { try await core.seenNews(program: $0.id) } }
    }

    // MARK: Work that belongs to a program

    /// Whether the job shows on the card of a program instead of one of its own.
    func program(changedBy job: JobView) -> ProgramView? {
        guard job.kind != .setup, let program = job.program.flatMap(program), program.shown else { return nil }
        return program
    }

    /// What is being done to a program, or went wrong with it.
    func work(on program: ProgramView) -> JobView? {
        library.jobs.last { $0.program == program.id && $0.hasCard && !newWork.contains($0.id) && !isSaid($0, by: program) }
    }

    /// The program itself says what it lacks, and the failed download would say it again.
    private func isSaid(_ job: JobView, by program: ProgramView) -> Bool {
        job.kind == .component && job.phase == .failed && program.problem?.code == "needs-component"
    }

    /// With the message of the program goes the one of the job, or it would come up after it.
    func forgetFailedComponent(of program: ProgramView) async {
        for job in library.jobs where job.program == program.id && isSaid(job, by: program) { await dismiss(job) }
    }

    /// The same in words. Nil when nothing goes on.
    func wordsForWork(on program: ProgramView) -> String? {
        if isMoving(program) { return Strings.Home.updating }
        guard !program.fixing, let work = work(on: program) else { return nil }
        return work.phase.isActive ? Strings.Add.words(for: status(of: work), of: work) : Strings.Home.needsAttention
    }

    /// What is selected for a job.
    func target(of job: JobView) -> String { program(changedBy: job)?.id ?? job.id }

    /// A ring for less than half a second would only flicker.
    func workBegan(_ job: JobView) {
        newWork.insert(job.id)
        Task {
            try? await Task.sleep(for: .milliseconds(500))
            newWork.remove(job.id)
        }
    }

    /// The card says for a moment what was done.
    func workEnded(_ job: JobView, on program: ProgramView) {
        justDone[program.id] = job.work
        Task {
            try? await Task.sleep(for: .seconds(4))
            if justDone[program.id] == job.work { justDone[program.id] = nil }
        }
    }
}
