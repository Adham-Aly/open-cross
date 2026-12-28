import CoreBindings

/// Everything the interface can ask of the core. `LiveCore` is the real one, `DemoCore` has sample data.
/// Only `AppModel` calls it.
protocol CoreClient: Sendable {
    /// Events in the order the core sent them. One consumer only.
    var events: AsyncStream<CoreEvent> { get }

    /// Connects, recovers interrupted jobs and repairs launchers. Call before anything else; safe to repeat after a failure.
    func startup() async throws
    /// Ends commands and background work before the app quits, and waits for that, up to ten seconds.
    /// Open programs keep running.
    func close() async throws
    func library() async throws -> Library

    // Jobs return an ID at once and report through events.
    func setUpEngine(localArchive: String?) async throws -> String
    /// Quick: for the words while something is held over the window.
    func look(paths: [String]) async throws -> DropLook
    /// `with`: files that somebody has brought for what is missing beside the program.
    func inspect(path: String, with: [String]) async throws -> Offer
    func install(path: String, bottle: String?, showInstaller: Bool, with: [String]) async throws -> String
    func addSteam(localInstaller: String?) async throws -> String
    func choosePrograms(job: String, paths: [String]) async throws
    /// Whether what was dropped belongs to the program, or is one of its own.
    func answerDrop(job: String, addToProgram: Bool) async throws
    func answerPassword(job: String, password: String) async throws
    func cancel(job: String) async throws
    func retry(job: String, with: RetryWith) async throws -> String
    func dismissJob(job: String) async throws

    // Programs.
    func openProgram(program: String) async throws
    /// With its app ID, Steam shows the page of a game.
    func openSteam(app: UInt32?) async throws
    func openFile(program: String, file: String, copy: Bool) async throws
    /// Finds out what the files are to this program, and begins when that is clear.
    func dropOn(program: String, paths: [String]) async throws -> DropResult
    /// They belong to this program. Returns the job.
    func addTo(program: String, paths: [String]) async throws -> String
    func removeAdditions(program: String, ids: [String]) async throws
    func stop(program: String) async throws
    /// The two answers to a start that does not go on. The second closes it first.
    func keepWaiting(program: String) async throws
    func openAgain(program: String) async throws
    /// The person has read `news`.
    func seenNews(program: String) async throws
    func acknowledge(program: String) async throws
    func rename(program: String, name: String) async throws
    func setShown(program: String, shown: Bool) async throws
    func saveSettings(program: String, settings: SettingsView) async throws
    func addFolder(program: String, path: String, writable: Bool) async throws
    func removeFolder(program: String, letter: String) async throws
    /// What could start the program, the likeliest first.
    func startFiles(program: String) async throws -> [FoundProgram]
    /// One of these, or any file in the program's folder.
    func setStartFile(program: String, path: String) async throws
    /// Another file of the program, as a hidden program of its own. Returns its ID.
    func addStartFile(program: String, path: String) async throws -> String
    /// Installers of components and other things to run once that lie in its folder.
    func setupFiles(program: String) async throws -> [SetupFile]
    /// One after another, then opens the program. Returns the job.
    func runSetupFiles(program: String, paths: [String]) async throws -> String
    /// Where its files and saves are.
    func places(program: String) async throws -> [PlaceView]
    func duplicate(program: String) async throws
    func undoInstall(program: String) async throws
    /// One of `earlierSaves`. The present ones become a copy as well. Stops the program first; after a failure nothing has changed.
    func bringEarlierSavesBack(program: String, id: String) async throws
    /// Tries once more what `engineNotice` tells of. Stops it first. Can take minutes.
    func moveToNewestEngine(program: String) async throws
    /// What `remove` is about. Measures, which can take seconds.
    func beforeRemove(program: String) async throws -> RemoveOffer
    /// With everything it has saved, for good. A game of Steam: Steam asks first.
    func remove(program: String) async throws
    /// Puts its saves into a new folder there. Returns that.
    func saveCopy(program: String, folder: String) async throws -> String
    /// Nil when this is no such folder.
    func savesCopy(path: String) async throws -> SavesCopy?
    func bringSavesBack(program: String, path: String) async throws -> SavesBack

    // Help.
    func nextFix(program: String) async throws -> FixOffer?
    func applyFix(program: String, fix: String) async throws -> String?
    func undoFixes(program: String) async throws
    /// A copy to show, without the names of the person and the Mac.
    func logPath(program: String) async throws -> String?
    /// The same of the log that a message names. Also when the core could not begin.
    func logToShow(_ log: String) async throws -> String
    func report(program: String) async throws -> String

    // Advanced.
    func runTool(program: String, tool: WindowsTool) async throws
    func runCommand(program: String, command: String) async throws -> String
    func cDrive(program: String) async throws -> String

    // Settings window.
    func storage() async throws -> StorageView
    func setSteamDir(folder: String) async throws
    func deleteDownloads() async throws
    func exportEngine(folder: String) async throws
    /// Takes some seconds.
    func removal() async throws -> RemovalView
    /// Ends with the app. Returns what stays in our folders. `shown`: what the person has agreed to. When more would go, nothing does.
    func removeEverything(filesToo: Bool, shown: [RemovalItem]) async throws -> [RemovalItem]
}

extension CoreClient {
    func inspect(path: String) async throws -> Offer { try await inspect(path: path, with: []) }
    func install(path: String, bottle: String?, showInstaller: Bool) async throws -> String {
        try await install(path: path, bottle: bottle, showInstaller: showInstaller, with: [])
    }
}
