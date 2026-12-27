import CoreBindings
import CoreTesting
import Foundation
import Synchronization
import Testing

@testable import OpenCrossKit

/// Why a function of `CoreTesting` failed.
struct TestingError: Error, CustomStringConvertible {
    let description: String

    static func check(_ error: UnsafeMutablePointer<CChar>?) throws {
        guard let error else { return }
        defer { opencross_testing_free(error) }
        throw TestingError(description: String(cString: error))
    }
}

/// What a fake Windows program does, as `oc_testkit::Behaviour` reads it.
struct Behaviour: Encodable, Sendable {
    struct Write: Encodable, Sendable {
        let path: String
        let program: Behaviour
    }
    struct Shortcut: Encodable, Sendable {
        let path: String
        let target: String
    }

    var sleep_ms = 0
    var exit = 0
    var crash = false
    var prints: String?
    var writes: [Write] = []
    var shortcut: [Shortcut] = []

    static let runsUntilStopped = Behaviour(sleep_ms: 600_000)

    /// An installer that puts these programs on the disk, each with a shortcut on the desktop.
    static func installs(_ programs: [String: Behaviour], after milliseconds: Int = 0) -> Behaviour {
        var installer = Behaviour(sleep_ms: milliseconds)
        for (name, program) in programs.sorted(by: { $0.key < $1.key }) {
            let path = "C:\\Program Files\\\(name)\\\(name).exe"
            installer.writes.append(Write(path: path, program: program))
            installer.shortcut.append(Shortcut(path: "C:\\users\\Public\\Desktop\\\(name).lnk", target: path))
        }
        return installer
    }
}

/// One folder with everything of OpenCross in it, for the real core on the fake engine.
final class LiveHome: Sendable {
    let folder: URL
    /// The address of what Rust keeps for it. Nil once that is gone.
    private let home: Mutex<UInt?>

    /// Written by `tools/ffi.sh`.
    private static let programs = URL(filePath: #filePath).appending(path: "../../../../../.build/shared/programs").standardized.path

    init() throws {
        var made: OpaquePointer?
        try TestingError.check(opencross_testing_home(Self.programs, &made))
        let pointer = try #require(made)
        home = Mutex(UInt(bitPattern: pointer))
        folder = URL(filePath: String(cString: opencross_testing_path(pointer)))
    }

    deinit { end() }

    /// Deletes the folder and ends what still runs in it. Not left to the last one who knows it: a window can keep the model,
    /// and with it this, until the process ends.
    func end() {
        let last = home.withLock { home in
            defer { home = nil }
            return home
        }
        guard let last, let pointer = OpaquePointer(bitPattern: last) else { return }
        do {
            try TestingError.check(opencross_testing_end(pointer))
        } catch {
            Issue.record("the folder of a test was not cleaned up: \(error)")
        }
    }

    private func use(_ call: (OpaquePointer) throws -> Void) throws {
        try home.withLock { try call(#require($0.flatMap { OpaquePointer(bitPattern: $0) }, "the folder is gone")) }
    }

    /// A second one while the first is open is refused, as a second copy of the app is.
    func connect(_ sink: any EventSink) throws -> any CoreApiProtocol {
        var core: UInt64 = 0
        try use { try TestingError.check(opencross_testing_core($0, FfiConverterTypeEventSink_lower(sink), &core)) }
        return CoreApi(unsafeFromHandle: core)
    }

    /// Waits until no core holds the folder: one that is closed goes with the last task that knows it.
    func isFree() async throws {
        let lock = open(folder.appending(path: "support/app.lock").path, O_RDONLY | O_CLOEXEC)
        try #require(lock >= 0)
        defer { close(lock) }
        let end = ContinuousClock.now + generousTime
        while flock(lock, LOCK_EX | LOCK_NB) != 0 {
            try #require(ContinuousClock.now < end, "the closed core still holds its folder")
            try await Task.sleep(for: .milliseconds(5))
        }
    }

    /// Puts programs into the library before a core is there: "Program 1", and "Program 1 Part 2" installed with it.
    func fill(_ bottles: UInt32, programsInEach programs: UInt32 = 1) throws {
        try use { try TestingError.check(opencross_testing_fill_bottles($0, bottles, programs)) }
    }

    /// Writes a Windows program into the person's Downloads folder, or beside it with `in`. Returns its path.
    @discardableResult
    func program(_ name: String, _ behaviour: Behaviour, windows: Bool = true, in place: String = "Downloads") throws -> String {
        let path = person.appending(path: "\(place)/\(name)").path
        let json = String(decoding: try JSONEncoder().encode(behaviour), as: UTF8.self)
        try TestingError.check(opencross_testing_program(path, json, windows))
        return path
    }

    func document(_ name: String, in place: String) throws -> String {
        let file = person.appending(path: "\(place)/\(name)")
        try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data("text".utf8).write(to: file)
        return file.path
    }

    private var person: URL { folder.appending(path: "home") }
}

/// The model on the real core.
@MainActor final class Live {
    let home: LiveHome
    let core: LiveCore
    let desktop = DemoDesktop()
    let model: AppModel

    init(_ home: LiveHome) {
        self.home = home
        core = LiveCore(connect: { try home.connect($0) })
        model = AppModel(core: core, desktop: desktop)
    }

    /// Runs a test over a folder of its own, by default with the engine set up, and ends everything after it.
    static func run(engine: Bool = true, _ test: (Live) async throws -> Void) async throws {
        let home = try LiveHome()
        defer { home.end() }
        try await run(in: home, engine: engine, test)
    }

    private static func run(in home: LiveHome, engine: Bool, _ test: (Live) async throws -> Void) async throws {
        let live = Live(home)
        await live.model.start()
        #expect(live.model.phase == .ready)
        // An open alert holds on to the model.
        defer { live.model.failure = nil }
        do {
            if engine {
                await live.model.setUpEngine()
                try await live.until("the engine is there") { live.model.library.isEngineReady }
            }
            try await test(live)
        } catch {
            await live.model.close()
            throw error
        }
        await live.model.close()
    }

    /// Waits for what the core brings about. An alert nobody expects ends the wait.
    func until(
        _ what: Comment, failing: Bool = false, sourceLocation: SourceLocation = #_sourceLocation, _ condition: () throws -> Bool
    ) async throws {
        let end = ContinuousClock.now + generousTime
        while try !condition() {
            if !failing, let failure = model.failure {
                Issue.record("\(what): \(failure.message)", sourceLocation: sourceLocation)
                throw TestingError(description: "an alert")
            }
            guard ContinuousClock.now < end else {
                Issue.record("\(what) did not happen: \(model.library)", sourceLocation: sourceLocation)
                throw TestingError(description: "out of time")
            }
            try await Task.sleep(for: .milliseconds(5))
        }
    }

    /// The next question.
    func sheet() async throws -> AppModel.Sheet? {
        try await until("a sheet") {
            if case .checking? = model.sheet { false } else { model.sheet != nil }
        }
        return model.sheet
    }

    /// Adds a file as a person does: its sheet, then the main button.
    func offer(_ file: String) async throws -> Offer {
        model.add([file])
        var offer: Offer?
        try await until("the sheet of \(Format.fileName(file))") {
            if case .add(let found)? = model.sheet { offer = found }
            return offer != nil
        }
        return try #require(offer)
    }

    /// Installs and returns the program, which is selected then.
    func install(_ file: String, into bottle: String? = nil) async throws -> ProgramView {
        await model.accept(try await offer(file), bottle: bottle, showInstaller: true)
        try await until("the program of \(Format.fileName(file))") {
            #expect(model.selectedJob?.phase != .failed, "\(String(describing: model.selectedJob?.message))")
            return model.selectedProgram != nil && model.runningJobs.isEmpty
        }
        return try #require(model.selectedProgram)
    }

    func program(_ id: ProgramView.ID) throws -> ProgramView { try #require(model.program(id)) }
}
