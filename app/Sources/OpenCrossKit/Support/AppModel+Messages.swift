import CoreBindings

/// Turns the actions of a message into buttons, and the buttons into calls.
extension AppModel {
    /// Buttons for a message shown in a page or a card.
    func buttons(for message: UiMessage, about subject: Subject) -> [MessageButton] {
        message.actions.filter { canRun($0, of: message, about: subject) }.map {
            switch $0 {
            case .useLocalFile where isEngine(subject): MessageButton($0, about: subject, title: Strings.Shell.useSavedCopy)
            // Such as Microsoft's installer, which is no file of the program itself.
            case .addFile where message.missing.isEmpty: MessageButton($0, about: subject, title: Strings.Model.addFile)
            default: MessageButton($0, about: subject)
            }
        }
    }

    private func isEngine(_ subject: Subject) -> Bool {
        if case .job(let id) = subject { job(id)?.kind == .setup } else { subject == .engine }
    }

    /// Buttons for an alert. Every alert can be closed without doing anything.
    func buttons(for failure: Failure) -> [MessageButton] {
        var actions = failure.message.actions.filter { action in
            switch action {
            case .retry: failure.again != nil
            case .stopAndContinue where failure.subject.isProgram: failure.again != nil && failure.subject.id.flatMap(program) != nil
            default: canRun(action, of: failure.message, about: failure.subject)
            }
        }
        if !actions.contains(.dismiss) { actions.append(.dismiss) }
        return actions.map {
            let another = $0 == .addFile ? Strings.Model.chooseAnother : nil
            return MessageButton($0, about: failure.subject, title: failure.titles[$0] ?? another)
        }
    }

    private func canRun(_ action: UiAction, of message: UiMessage, about subject: Subject) -> Bool {
        if [.dismiss, .updateMac].contains(action) || action == .showLog && message.logPath != nil { return true }
        // Copying a file or sharing its folder needs to know the file: the sheet `access` asks that.
        switch subject {
        case .job(let id):
            guard let job = job(id) else { return false }
            return action == .chooseProgram
                ? !job.choices.isEmpty
                : [.retry, .showInstaller, .stopAndContinue, .useLocalFile, .chooseFile, .removeProgram, .showLog, .copyReport].contains(action)
                    || [.addFile, .runSetupFiles].contains(action) && job.program.flatMap(program) != nil
        case .program(let id):
            return program(id) != nil
                && [
                    .retry, .stop, .keepWaiting, .openAgain, .addFile, .chooseProgram, .runSetupFiles, .tryFix, .removeProgram, .showLog, .copyReport,
                ].contains(action)
        case .engine: return [.retry, .useLocalFile].contains(action)
        case .app, .settings: return false
        }
    }

    func run(_ action: UiAction, of message: UiMessage, about subject: Subject) async {
        if action == .showLog, let log = message.logPath {
            await perform(subject) { [self] in desktop.openLog(try await core.logToShow(log)) }
            return
        }
        if action == .updateMac { return desktop.openSoftwareUpdate() }
        switch subject {
        case .job(let id): if let job = job(id) { await run(action, about: job) }
        case .program(let id):
            guard let program = program(id) else { return }
            // Its Try Again opens nothing.
            if action == .retry, message == program.engineNotice { return await moveToNewestEngine(program) }
            await run(action, about: program)
        case .engine:
            switch action {
            case .retry: await setUpEngine()
            case .useLocalFile: await setUpEngineFromFile()
            default: break
            }
        case .app, .settings: break
        }
    }

    /// The answer to the alert of a failed call.
    func answer(_ failure: Failure, with action: UiAction) async {
        if self.failure?.id == failure.id { self.failure = nil }
        switch (action, failure.subject) {
        case (.dismiss, _): break
        case (.retry, _): await failure.again?()
        case (.stopAndContinue, .program(let id)):
            guard let program = program(id), await stop(program) else { return }
            await failure.again?()
        default: await run(action, of: failure.message, about: failure.subject)
        }
        // Nothing else shows it.
        if case .job(let id) = failure.subject, let job = job(id), job.kind == .addition, job.phase == .failed { await dismiss(job) }
    }

    private func run(_ action: UiAction, about job: JobView) async {
        switch action {
        case .retry: await retry(job, with: .same)
        case .showInstaller: await retry(job, with: .showInstaller)
        case .stopAndContinue: await retry(job, with: .stopFirst)
        case .useLocalFile:
            let file = job.kind == .setup ? await chooseEngine() : await choose { await $0.chooseFile(message: Strings.Model.chooseInstaller) }
            if let file { await retry(job, with: .localFile(path: file)) }
        case .chooseProgram: sheet = .choose(job)
        case .removeProgram, .dismiss: await dismiss(job)
        case .showLog: await showLog(of: .job(job.id))
        case .copyReport: await showReport(of: .job(job.id))
        case .addFile: if let program = job.program.flatMap(program) { await chooseSomething(for: program) }
        case .runSetupFiles: if let program = job.program.flatMap(program) { await askForSetupFiles(of: program) }
        case .chooseFile:
            // Nothing can be made of it, so another one takes its place.
            await dismiss(job)
            showWhatToAdd()
        case .tryFix, .addFolder, .openCopy, .stop, .updateMac, .keepWaiting, .openAgain: break
        }
    }

    func run(_ action: UiAction, about program: ProgramView) async {
        switch action {
        case .retry:
            await forgetFailedComponent(of: program)
            await open(program)
        case .stop: await stop(program)
        case .keepWaiting: await keepWaiting(for: program)
        case .openAgain: await openAgain(program)
        case .addFile: await chooseSomething(for: program)
        case .chooseProgram: await askForStartFile(of: program)
        case .runSetupFiles: await askForSetupFiles(of: program)
        case .tryFix: await beginFix(program)
        case .removeProgram: await askToDelete(program)
        case .showLog: await showLog(of: .program(program.id))
        case .copyReport: await showReport(of: .program(program.id))
        case .dismiss:
            await forgetFailedComponent(of: program)
            await acknowledge(program)
        case .showInstaller, .stopAndContinue, .addFolder, .openCopy, .useLocalFile, .chooseFile, .updateMac: break
        }
    }
}
