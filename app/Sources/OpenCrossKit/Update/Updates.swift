import AppKit
import CoreBindings
import Observation
import SwiftUI

/// Looks once a day for a newer version of the app, and installs it when somebody says so.
@MainActor @Observable final class Updates {
    enum Stage: Equatable {
        case looking, upToDate
        case offered(Release)
        case downloading(Double)
        case checking
        /// Everything is ready, but the app is needed: what is in use, by name.
        case waiting([String])
        case failed(UpdateFault)
    }

    private(set) var stage = Stage.looking
    @ObservationIgnored private let model: AppModel
    @ObservationIgnored private let source: ReleaseSource
    @ObservationIgnored private let files: UpdateFiles
    @ObservationIgnored private let version: String
    /// Looks by itself, once a day.
    @ObservationIgnored private var clock: Task<Void, Never>?
    /// The one look or installation that is under way.
    @ObservationIgnored private var work: Task<Void, Never>?
    @ObservationIgnored private lazy var window = UpdateWindow(self)

    /// Nil outside of an app bundle, and for a development copy.
    init?(model: AppModel) {
        guard let id = Bundle.main.bundleIdentifier, Self.apply(to: id, environment: ProcessInfo.processInfo.environment),
            let source = ReleaseSource(info: Bundle.main.infoDictionary), let version = Bundle.main.infoDictionary?["CFBundleVersion"] as? String
        else { return nil }
        (self.model, self.source, self.version) = (model, source, version)
        files = UpdateFiles(app: Bundle.main.bundleURL, bundleID: id)
        model.beforeRemoval = { [weak self] in await self?.end() }
        model.afterRefusedRemoval = { [weak self] in self?.start() }
    }

    /// A development copy works in a folder of its own, but has the preferences of the real app.
    static func apply(to bundle: String?, environment: [String: String]) -> Bool {
        bundle != nil && (bundle != Brand.bundleID || environment["OPENCROSS_HOME"] == nil)
    }

    // MARK: Looking

    /// From now on it looks by itself. That fails silently: nobody has asked.
    func start() {
        guard clock == nil, !model.isLeaving else { return }
        // Of an update that ended with this start, or that was never finished.
        if work == nil { files.clean() }
        clock = Task { [weak self] in
            while !Task.isCancelled {
                if let self, work == nil, Remembered.isDue { begin { await $0.look(byHand: false) } }
                try? await Task.sleep(for: .seconds(3600))
            }
        }
    }

    /// Asked for by hand, so there is an answer in any case.
    func check() {
        guard !model.isLeaving else { return }
        window.show()
        guard work == nil else { return }
        begin { await $0.look(byHand: true) }
    }

    private func begin(_ step: @escaping @MainActor (Updates) async -> Void) {
        work = Task {
            await step(self)
            work = nil
        }
    }

    private func look(byHand: Bool) async {
        stage = .looking
        do {
            let release = try await latest()
            Remembered.lookedNow()
            guard Version.isNewer(release.version, than: version) else { return stage = .upToDate }
            // Somebody may have asked while it looked by itself.
            if !byHand, !window.isShown {
                guard release.version != Remembered.skipped else { return }
                // Never over the windows of another app.
                while !NSApp.isActive { try await Task.sleep(for: .seconds(1)) }
            }
            try Task.checkCancellation()
            stage = .offered(release)
            window.show()
        } catch {
            fail(error)
        }
    }

    private func latest() async throws -> Release {
        let data: Data
        do {
            let response: URLResponse
            (data, response) = try await Self.session.data(from: source.latest)
            guard (response as? HTTPURLResponse)?.statusCode == 200 else { throw UpdateFault.notLooked }
        } catch { throw UpdateFiles.fault(error, .notLooked) }
        return try source.release(from: data)
    }

    /// Keeps nothing, and does not tell the person's languages. macOS allows HTTPS only.
    private static let session: URLSession = {
        let settings = URLSessionConfiguration.ephemeral
        settings.httpAdditionalHeaders = ["Accept-Language": "en"]
        settings.urlCache = nil
        settings.timeoutIntervalForRequest = 30
        return URLSession(configuration: settings)
    }()

    private func fail(_ error: any Error) {
        if !Task.isCancelled { stage = .failed(error as? UpdateFault ?? .notInstalled) }
    }

    // MARK: Answers

    func install(_ release: Release) {
        guard work == nil else { return }
        begin { await $0.put(release) }
    }

    func skip(_ release: Release) {
        Remembered.skipped = release.version
        window.close()
    }

    /// The window is closed. An update that only waits goes on, whatever else was going on is called off.
    func dismissed() {
        if case .waiting = stage { return }
        work?.cancel()
    }

    func close() { window.close() }

    /// Also one that waits.
    func callOff() {
        work?.cancel()
        window.close()
    }

    /// Before everything of ours is removed. When this returns, nothing is written any more.
    func end() async {
        clock?.cancel()
        clock = nil
        let last = work
        callOff()
        await last?.value
        files.clean()
    }

    // MARK: Installing

    private func put(_ release: Release) async {
        stage = .downloading(0)
        defer { if Task.isCancelled { files.clean() } }
        do {
            try files.canReplace()
            let archive = try await files.load(release, with: Self.session) { @MainActor [weak self] part in self?.stage = .downloading(part) }
            stage = .checking
            let new = try await files.unpack(archive, of: release)
            // Whoever quits while it waits is asked again at the next start.
            Remembered.lookAtNextStart()
            while model.isInUse {
                stage = .waiting(model.inUse)
                window.show()
                try await model.untilNothingIsInUse()
            }
            try Task.checkCancellation()
            // From here to the end of the app nothing else gets its turn.
            let old = try files.replace(with: new)
            do { try files.openAgain(old: old) } catch {
                _ = try files.replace(with: old)
                throw error
            }
            // Not in this task: before it ends, the app has work for the main actor.
            RunLoop.main.perform { MainActor.assumeIsolated { NSApp.terminate(nil) } }
        } catch {
            guard !Task.isCancelled else { return }
            files.clean()
            fail(error)
            window.show()
        }
    }

    /// In the preferences of the app, which are removed with everything else.
    private enum Remembered {
        private static var store: UserDefaults { .standard }
        /// A clock that was wrong for a while must not keep it from looking.
        static var isDue: Bool {
            let past = Date.now.timeIntervalSince(store.object(forKey: "lastUpdateCheck") as? Date ?? .distantPast)
            return past < 0 || past >= 86_400
        }
        static func lookedNow() { store.set(Date.now, forKey: "lastUpdateCheck") }
        static func lookAtNextStart() { store.removeObject(forKey: "lastUpdateCheck") }
        static var skipped: String? {
            get { store.string(forKey: "skippedVersion") }
            set { store.set(newValue, forKey: "skippedVersion") }
        }
    }
}

extension AppModel {
    /// An update would close the app under somebody's hands: a program is open, something is being done, or a question is open.
    var isInUse: Bool { !inUse.isEmpty || callsUnderWay > 0 || sheet != nil || failure != nil || isChoosing || removal != nil }

    /// What of it has a name: open programs and what is being installed.
    var inUse: [String] {
        let programs = library.programs.filter { $0.isBusy || opening.contains($0.id) || isMoving($0) }
        let jobs = runningJobs.map { $0.kind == .setup ? Strings.Update.engine : Strings.Common.quoted($0.title) }
        return (programs.map { Strings.Common.quoted($0.name) } + jobs).reduce(into: []) { if !$0.contains($1) { $0.append($1) } }
    }

    /// Ends early when the task is called off.
    func untilNothingIsInUse() async throws {
        while isInUse {
            try Task.checkCancellation()
            let changes = AsyncStream<Void> { next in
                withObservationTracking { _ = isInUse } onChange: { next.finish() }
            }
            // The change is told just before it is made, and this goes on after it.
            for await _ in changes {}
            await Task.yield()
        }
    }
}

struct UpdateItem: View {
    let model: AppModel
    let updates: Updates?

    var body: some View {
        // The page of a copy that has to be moved first says what to do.
        Button(Strings.Update.check) { updates?.check() }.disabled(updates == nil || model.isTranslocated || model.isLeaving)
    }
}
