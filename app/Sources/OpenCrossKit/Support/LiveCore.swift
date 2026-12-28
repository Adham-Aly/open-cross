import CoreBindings
import Foundation
import Synchronization

/// The real core. Its calls block, so none of them runs on the main thread.
///
/// `CoreApi` is thread safe, and some calls last as long as a Windows command. So they run side by side:
/// Stop, Cancel and `library()` never wait for another call.
final class LiveCore: CoreClient {
    typealias Connect = @Sendable (any EventSink) throws -> any CoreApiProtocol

    let events: AsyncStream<CoreEvent>
    private let sink: StreamSink
    private let connect: Connect
    private let connection = Mutex<(any CoreApiProtocol)?>(nil)
    private let queue = DispatchQueue(label: "core", qos: .userInitiated, attributes: .concurrent)

    init(connect: @escaping Connect = { try CoreApi(supportDir: nil, sink: $0) }) {
        let (stream, continuation) = AsyncStream.makeStream(of: CoreEvent.self)
        events = stream
        sink = StreamSink(continuation: continuation)
        self.connect = connect
    }

    /// The core is created on first use, on a background queue, because that takes a lock and can fail.
    private func connected() throws -> any CoreApiProtocol {
        try connection.withLock { api in
            if let api { return api }
            let new = try connect(sink)
            api = new
            return new
        }
    }

    private func call<T: Sendable>(_ body: @escaping @Sendable (any CoreApiProtocol) throws -> T) async throws -> T {
        try await withCheckedThrowingContinuation { continuation in
            queue.async {
                continuation.resume(with: Result { try body(self.connected()) })
            }
        }
    }

    func startup() async throws { try await call { try $0.startup() } }
    func close() async throws {
        // Closing must not create a core.
        guard connection.withLock({ $0 != nil }) else { return }
        try await call { try $0.close() }
    }
    func library() async throws -> Library { try await call { try $0.library() } }

    func setUpEngine(localArchive: String?) async throws -> String {
        try await call { try $0.setUpEngine(localArchive: localArchive) }
    }
    func look(paths: [String]) async throws -> DropLook { try await call { $0.look(paths: paths) } }
    func inspect(path: String, with: [String]) async throws -> Offer {
        try await call { try $0.inspect(path: path, with: with) }
    }
    func install(path: String, bottle: String?, showInstaller: Bool, with: [String]) async throws -> String {
        try await call { try $0.install(path: path, bottle: bottle, showInstaller: showInstaller, with: with) }
    }
    func addSteam(localInstaller: String?) async throws -> String {
        try await call { try $0.addSteam(localInstaller: localInstaller) }
    }
    func choosePrograms(job: String, paths: [String]) async throws {
        try await call { try $0.choosePrograms(job: job, paths: paths) }
    }
    func answerDrop(job: String, addToProgram: Bool) async throws {
        try await call { try $0.answerDrop(job: job, addToProgram: addToProgram) }
    }
    func answerPassword(job: String, password: String) async throws {
        try await call { try $0.answerPassword(job: job, password: password) }
    }
    func cancel(job: String) async throws { try await call { try $0.cancel(job: job) } }
    func retry(job: String, with: RetryWith) async throws -> String {
        try await call { try $0.retry(job: job, with: with) }
    }
    func dismissJob(job: String) async throws { try await call { try $0.dismissJob(job: job) } }

    func openProgram(program: String) async throws {
        try await call { try $0.openProgram(program: program) }
    }
    func openSteam(app: UInt32?) async throws { try await call { try $0.openSteam(app: app) } }
    func openFile(program: String, file: String, copy: Bool) async throws {
        try await call { try $0.openFile(program: program, file: file, copy: copy) }
    }
    func dropOn(program: String, paths: [String]) async throws -> DropResult {
        try await call { try $0.dropOn(program: program, paths: paths) }
    }
    func addTo(program: String, paths: [String]) async throws -> String {
        try await call { try $0.addTo(program: program, paths: paths) }
    }
    func removeAdditions(program: String, ids: [String]) async throws {
        try await call { try $0.removeAdditions(program: program, ids: ids) }
    }
    func seenNews(program: String) async throws { try await call { try $0.seenNews(program: program) } }
    func stop(program: String) async throws { try await call { try $0.stop(program: program) } }
    func keepWaiting(program: String) async throws { try await call { try $0.keepWaiting(program: program) } }
    func openAgain(program: String) async throws { try await call { try $0.openAgain(program: program) } }
    func acknowledge(program: String) async throws {
        try await call { try $0.acknowledge(program: program) }
    }
    func rename(program: String, name: String) async throws {
        try await call { try $0.rename(program: program, name: name) }
    }
    func setShown(program: String, shown: Bool) async throws {
        try await call { try $0.setShown(program: program, shown: shown) }
    }
    func saveSettings(program: String, settings: SettingsView) async throws {
        try await call { try $0.saveSettings(program: program, settings: settings) }
    }
    func addFolder(program: String, path: String, writable: Bool) async throws {
        try await call { try $0.addFolder(program: program, path: path, writable: writable) }
    }
    func removeFolder(program: String, letter: String) async throws {
        try await call { try $0.removeFolder(program: program, letter: letter) }
    }
    func startFiles(program: String) async throws -> [FoundProgram] { try await call { try $0.startFiles(program: program) } }
    func setStartFile(program: String, path: String) async throws {
        try await call { try $0.setStartFile(program: program, path: path) }
    }
    func addStartFile(program: String, path: String) async throws -> String {
        try await call { try $0.addStartFile(program: program, path: path) }
    }
    func setupFiles(program: String) async throws -> [SetupFile] { try await call { try $0.setupFiles(program: program) } }
    func runSetupFiles(program: String, paths: [String]) async throws -> String {
        try await call { try $0.runSetupFiles(program: program, paths: paths) }
    }
    func places(program: String) async throws -> [PlaceView] { try await call { try $0.places(program: program) } }
    func duplicate(program: String) async throws {
        try await call { try $0.duplicate(program: program) }
    }
    func undoInstall(program: String) async throws {
        try await call { try $0.undoInstall(program: program) }
    }
    func bringEarlierSavesBack(program: String, id: String) async throws {
        try await call { try $0.bringEarlierSavesBack(program: program, id: id) }
    }
    func moveToNewestEngine(program: String) async throws {
        try await call { try $0.moveToNewestEngine(program: program) }
    }
    func beforeRemove(program: String) async throws -> RemoveOffer { try await call { try $0.beforeRemove(program: program) } }
    func remove(program: String) async throws { try await call { try $0.remove(program: program) } }
    func saveCopy(program: String, folder: String) async throws -> String {
        try await call { try $0.saveCopy(program: program, folder: folder) }
    }
    func savesCopy(path: String) async throws -> SavesCopy? { try await call { try $0.savesCopy(folder: path) } }
    func bringSavesBack(program: String, path: String) async throws -> SavesBack {
        try await call { try $0.bringSavesBack(program: program, copy: path) }
    }

    func nextFix(program: String) async throws -> FixOffer? {
        try await call { try $0.nextFix(program: program) }
    }
    func applyFix(program: String, fix: String) async throws -> String? {
        try await call { try $0.applyFix(program: program, fix: fix) }
    }
    func undoFixes(program: String) async throws {
        try await call { try $0.undoFixes(program: program) }
    }
    func logPath(program: String) async throws -> String? {
        try await call { try $0.logPath(program: program) }
    }
    func logToShow(_ log: String) async throws -> String {
        try await withCheckedThrowingContinuation { continuation in
            queue.async { continuation.resume(with: Result { try CoreBindings.logToShow(log: log) }) }
        }
    }
    func report(program: String) async throws -> String {
        try await call { try $0.report(program: program) }
    }

    func runTool(program: String, tool: WindowsTool) async throws {
        try await call { try $0.runTool(program: program, tool: tool) }
    }
    func runCommand(program: String, command: String) async throws -> String {
        try await call { try $0.runCommand(program: program, command: command) }
    }
    func cDrive(program: String) async throws -> String {
        try await call { try $0.cDrive(program: program) }
    }

    func storage() async throws -> StorageView { try await call { try $0.storage() } }
    func setSteamDir(folder: String) async throws {
        try await call { try $0.setSteamDir(folder: folder) }
    }
    func deleteDownloads() async throws { try await call { try $0.deleteDownloads() } }
    func exportEngine(folder: String) async throws {
        try await call { try $0.exportEngine(folder: folder) }
    }
    func removal() async throws -> RemovalView { try await call { try $0.removal() } }
    func removeEverything(filesToo: Bool, shown: [RemovalItem]) async throws -> [RemovalItem] {
        try await call { try $0.removeEverything(deleteFiles: filesToo, shown: shown) }
    }
}

/// The core reports from any thread. A stream keeps the order; the model reads it on the main actor.
private final class StreamSink: EventSink {
    private let continuation: AsyncStream<CoreEvent>.Continuation
    init(continuation: AsyncStream<CoreEvent>.Continuation) { self.continuation = continuation }
    func onEvent(event: CoreEvent) { continuation.yield(event) }
}
