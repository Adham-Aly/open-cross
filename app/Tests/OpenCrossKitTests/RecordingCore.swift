import CoreBindings
import Synchronization
import Testing

@testable import OpenCrossKit

/// A `DemoCore` that notes the calls made to it and can be told to refuse one.
final class RecordingCore: CoreClient {
    private struct State {
        var calls: [String] = []
        var refusals: [String: UiMessage] = [:]
        var held: Set<String> = []
    }

    let demo: DemoCore
    let events: AsyncStream<CoreEvent>
    private let continuation: AsyncStream<CoreEvent>.Continuation
    private let state = Mutex(State())

    init(_ library: Library = Demo.library(), pace: Duration = .milliseconds(2)) {
        demo = DemoCore(library, pace: pace)
        (events, continuation) = AsyncStream.makeStream(of: CoreEvent.self)
        Task { [demo, continuation] in for await event in demo.events { continuation.yield(event) } }
    }

    /// Everything but the reading of the library, which happens whenever something changed.
    var calls: [String] { state.withLock(\.calls) }

    /// The next call of this name fails.
    func refuse(_ name: String, _ code: String, actions: [UiAction] = [.dismiss], logPath: String? = nil) {
        var message = Demo.message(code, code, "", actions)
        message.logPath = logPath
        state.withLock { [message] in $0.refusals[name] = message }
    }

    /// Calls of this name wait until `release`, so that a test can look at what is shown meanwhile, however slow the Mac is.
    func hold(_ name: String) { _ = state.withLock { $0.held.insert(name) } }
    func release(_ name: String) { _ = state.withLock { $0.held.remove(name) } }
    private func pass(_ name: String) async {
        while state.withLock({ $0.held.contains(name) }) { try? await Task.sleep(for: .milliseconds(5)) }
    }

    func send(_ event: CoreEvent) { continuation.yield(event) }

    private func note(_ name: String, _ parts: Any?...) async throws {
        let refusal = state.withLock { state in
            state.calls.append(([name] + parts.map { $0.map { "\($0)" } ?? "nil" }).joined(separator: " "))
            return state.refusals.removeValue(forKey: name)
        }
        if let refusal { throw CoreError.Failed(message: refusal) }
        await pass(name)
    }

    func startup() async throws { try await note("startup") }
    func close() async throws { try await note("close") }
    func library() async throws -> Library {
        if let refusal = state.withLock({ $0.refusals.removeValue(forKey: "library") }) { throw CoreError.Failed(message: refusal) }
        return try await demo.library()
    }

    func setUpEngine(localArchive: String?) async throws -> String {
        try await note("setUpEngine", localArchive)
        return try await demo.setUpEngine(localArchive: localArchive)
    }
    func look(paths: [String]) async throws -> DropLook {
        try await note("look", paths.joined(separator: ","))
        return try await demo.look(paths: paths)
    }
    func inspect(path: String, with: [String]) async throws -> Offer {
        try await with.isEmpty ? note("inspect", path) : note("inspect", path, with.joined(separator: ","))
        return try await demo.inspect(path: path, with: with)
    }
    func install(path: String, bottle: String?, showInstaller: Bool, with: [String]) async throws -> String {
        try await with.isEmpty
            ? note("install", path, bottle, showInstaller) : note("install", path, bottle, showInstaller, with.joined(separator: ","))
        return try await demo.install(path: path, bottle: bottle, showInstaller: showInstaller, with: with)
    }
    func addSteam(localInstaller: String?) async throws -> String {
        try await note("addSteam", localInstaller)
        return try await demo.addSteam(localInstaller: localInstaller)
    }
    func choosePrograms(job: String, paths: [String]) async throws {
        try await note("choosePrograms", job, paths.joined(separator: ","))
        try await demo.choosePrograms(job: job, paths: paths)
    }
    func answerDrop(job: String, addToProgram: Bool) async throws {
        try await note("answerDrop", job, addToProgram)
        try await demo.answerDrop(job: job, addToProgram: addToProgram)
    }
    /// Notes how long the password was, never what it was.
    func answerPassword(job: String, password: String) async throws {
        try await note("answerPassword", job, password.count)
        try await demo.answerPassword(job: job, password: password)
    }
    func cancel(job: String) async throws {
        try await note("cancel", job)
        try await demo.cancel(job: job)
    }
    func retry(job: String, with: RetryWith) async throws -> String {
        try await note("retry", job, with)
        return try await demo.retry(job: job, with: with)
    }
    func dismissJob(job: String) async throws {
        try await note("dismissJob", job)
        try await demo.dismissJob(job: job)
    }

    func openProgram(program: String) async throws {
        try await note("openProgram", program)
        try await demo.openProgram(program: program)
    }
    func openSteam(app: UInt32?) async throws {
        try await note("openSteam", app)
        try await demo.openSteam(app: app)
    }
    func openFile(program: String, file: String, copy: Bool) async throws {
        try await note("openFile", program, file, copy)
        try await demo.openFile(program: program, file: file, copy: copy)
    }
    func dropOn(program: String, paths: [String]) async throws -> DropResult {
        try await note("dropOn", program, paths.joined(separator: ","))
        return try await demo.dropOn(program: program, paths: paths)
    }
    func addTo(program: String, paths: [String]) async throws -> String {
        try await note("addTo", program, paths.joined(separator: ","))
        return try await demo.addTo(program: program, paths: paths)
    }
    func removeAdditions(program: String, ids: [String]) async throws {
        try await note("removeAdditions", program, ids.joined(separator: ","))
        try await demo.removeAdditions(program: program, ids: ids)
    }
    func seenNews(program: String) async throws {
        try await note("seenNews", program)
        try await demo.seenNews(program: program)
    }
    func stop(program: String) async throws {
        try await note("stop", program)
        try await demo.stop(program: program)
    }
    func keepWaiting(program: String) async throws {
        try await note("keepWaiting", program)
        try await demo.keepWaiting(program: program)
    }
    func openAgain(program: String) async throws {
        try await note("openAgain", program)
        try await demo.openAgain(program: program)
    }
    func acknowledge(program: String) async throws {
        try await note("acknowledge", program)
        try await demo.acknowledge(program: program)
    }
    func rename(program: String, name: String) async throws {
        try await note("rename", program, name)
        try await demo.rename(program: program, name: name)
    }
    func setShown(program: String, shown: Bool) async throws {
        try await note("setShown", program, shown)
        try await demo.setShown(program: program, shown: shown)
    }
    func saveSettings(program: String, settings: SettingsView) async throws {
        try await note("saveSettings", program)
        try await demo.saveSettings(program: program, settings: settings)
    }
    func addFolder(program: String, path: String, writable: Bool) async throws {
        try await note("addFolder", program, path, writable)
        try await demo.addFolder(program: program, path: path, writable: writable)
    }
    func removeFolder(program: String, letter: String) async throws {
        try await note("removeFolder", program, letter)
        try await demo.removeFolder(program: program, letter: letter)
    }
    func startFiles(program: String) async throws -> [FoundProgram] {
        try await note("startFiles", program)
        return try await demo.startFiles(program: program)
    }
    func setStartFile(program: String, path: String) async throws {
        try await note("setStartFile", program, path)
        try await demo.setStartFile(program: program, path: path)
    }
    func addStartFile(program: String, path: String) async throws -> String {
        try await note("addStartFile", program, path)
        return try await demo.addStartFile(program: program, path: path)
    }
    func setupFiles(program: String) async throws -> [SetupFile] {
        try await note("setupFiles", program)
        return try await demo.setupFiles(program: program)
    }
    func runSetupFiles(program: String, paths: [String]) async throws -> String {
        try await note("runSetupFiles", program, paths.joined(separator: ","))
        return try await demo.runSetupFiles(program: program, paths: paths)
    }
    /// Asked whenever details are shown, so it is not worth a note.
    func places(program: String) async throws -> [PlaceView] { try await demo.places(program: program) }
    func duplicate(program: String) async throws {
        try await note("duplicate", program)
        try await demo.duplicate(program: program)
    }
    func undoInstall(program: String) async throws {
        try await note("undoInstall", program)
        try await demo.undoInstall(program: program)
    }
    func bringEarlierSavesBack(program: String, id: String) async throws {
        try await note("bringEarlierSavesBack", program, id)
        try await demo.bringEarlierSavesBack(program: program, id: id)
    }
    func moveToNewestEngine(program: String) async throws {
        try await note("moveToNewestEngine", program)
        try await demo.moveToNewestEngine(program: program)
    }
    /// Asked whenever the question is shown, so it is not worth a note.
    /// Looking changes nothing, so it is not among the calls.
    func beforeRemove(program: String) async throws -> RemoveOffer {
        if let refusal = state.withLock({ $0.refusals.removeValue(forKey: "beforeRemove") }) { throw CoreError.Failed(message: refusal) }
        await pass("beforeRemove")
        return try await demo.beforeRemove(program: program)
    }
    func saveCopy(program: String, folder: String) async throws -> String {
        try await note("saveCopy", program, folder)
        return try await demo.saveCopy(program: program, folder: folder)
    }
    /// Asked about everything that is dropped, so it is not worth a note.
    func savesCopy(path: String) async throws -> SavesCopy? { try await demo.savesCopy(path: path) }
    func bringSavesBack(program: String, path: String) async throws -> SavesBack {
        try await note("bringSavesBack", program, path)
        return try await demo.bringSavesBack(program: program, path: path)
    }
    func remove(program: String) async throws {
        try await note("remove", program)
        try await demo.remove(program: program)
    }

    func nextFix(program: String) async throws -> FixOffer? {
        try await note("nextFix", program)
        return try await demo.nextFix(program: program)
    }
    func applyFix(program: String, fix: String) async throws -> String? {
        try await note("applyFix", program, fix)
        return try await demo.applyFix(program: program, fix: fix)
    }
    func undoFixes(program: String) async throws {
        try await note("undoFixes", program)
        try await demo.undoFixes(program: program)
    }
    func logPath(program: String) async throws -> String? {
        try await note("logPath", program)
        return try await demo.logPath(program: program)
    }
    func logToShow(_ log: String) async throws -> String {
        try await note("logToShow", log)
        return try await demo.logToShow(log)
    }
    func report(program: String) async throws -> String {
        try await note("report", program)
        return try await demo.report(program: program)
    }

    func runTool(program: String, tool: WindowsTool) async throws {
        try await note("runTool", program, tool)
        try await demo.runTool(program: program, tool: tool)
    }
    func runCommand(program: String, command: String) async throws -> String {
        try await note("runCommand", program, command)
        return try await demo.runCommand(program: program, command: command)
    }
    func cDrive(program: String) async throws -> String {
        try await note("cDrive", program)
        return try await demo.cDrive(program: program)
    }

    func storage() async throws -> StorageView {
        try await note("storage")
        return try await demo.storage()
    }
    func setSteamDir(folder: String) async throws {
        try await note("setSteamDir", folder)
        try await demo.setSteamDir(folder: folder)
    }
    func deleteDownloads() async throws {
        try await note("deleteDownloads")
        try await demo.deleteDownloads()
    }
    func exportEngine(folder: String) async throws {
        try await note("exportEngine", folder)
        try await demo.exportEngine(folder: folder)
    }
    func removal() async throws -> RemovalView {
        try await note("removal")
        return try await demo.removal()
    }
    func removeEverything(filesToo: Bool, shown: [RemovalItem]) async throws -> [RemovalItem] {
        try await note("removeEverything", filesToo, shown.count)
        return try await demo.removeEverything(filesToo: filesToo, shown: shown)
    }
}

/// A started model with its fakes.
@MainActor struct Fixture {
    let core: RecordingCore
    let desktop = DemoDesktop()
    let model: AppModel

    init(_ library: Library = Demo.library(), pace: Duration = .milliseconds(2)) async {
        core = RecordingCore(library, pace: pace)
        model = AppModel(core: core, desktop: desktop)
        model.today = Demo.now
        await model.start()
    }

    var notepad: ProgramView { get throws { try #require(model.program("notepad")) } }
}

extension AppModel {
    /// Of the open sheet.
    var fixStage: FixStage? { if case .fix(_, _, let stage)? = sheet { stage } else { nil } }
    var selectedJob: JobView? { selection.flatMap(job) }
}

/// How long a test waits for what has to happen. A Mac that is busy with builds gives it very little time, and only a test that
/// fails anyway ever waits so long.
let generousTime = Duration.seconds(900)

/// Waits for something that events bring about.
@MainActor func eventually(
    _ comment: Comment? = nil, sourceLocation: SourceLocation = #_sourceLocation, _ condition: () -> Bool
) async {
    let deadline = ContinuousClock.now + generousTime
    while !condition() {
        guard ContinuousClock.now < deadline else {
            Issue.record(comment ?? "did not happen in time", sourceLocation: sourceLocation)
            return
        }
        try? await Task.sleep(for: .milliseconds(1))
    }
}
