import AppKit
import CoreBindings
import Observation
import SwiftUI

/// Looks for a newer version of the app each time the app opens, and installs it when somebody says so.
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

    /// What the window says.
    private(set) var stage = Stage.looking
    /// The newer version, from the moment it is known. The main window offers it until it is installed, whatever was answered.
    private(set) var available: Release?
    @ObservationIgnored private let model: AppModel
    @ObservationIgnored private let version: String
    @ObservationIgnored private let files: UpdateFiles
    @ObservationIgnored private let latest: @MainActor () async throws -> Release
    /// Looks by itself.
    @ObservationIgnored private var clock: Task<Void, Never>?
    /// The one look or installation that is under way.
    @ObservationIgnored private var work: Task<Void, Never>?
    @ObservationIgnored private var turn = 0
    /// The window has been open since the app was opened. After that it no longer opens by itself.
    @ObservationIgnored private(set) var wasShown = false
    @ObservationIgnored private var window: UpdateWindow?

    /// `latest` asks for the newest release.
    init(model: AppModel, version: String, files: UpdateFiles, available: Release? = nil, latest: @escaping @MainActor () async throws -> Release) {
        (self.model, self.version, self.files, self.available, self.latest) = (model, version, files, available, latest)
        model.beforeRemoval = { [weak self] in await self?.end() }
        model.afterRefusedRemoval = { [weak self] in self?.start() }
    }

    /// Nil outside of an app bundle, and for a development copy.
    convenience init?(model: AppModel) {
        guard let id = Bundle.main.bundleIdentifier, Self.apply(to: id, environment: ProcessInfo.processInfo.environment),
            let source = ReleaseSource(info: Bundle.main.infoDictionary), let version = Bundle.main.infoDictionary?["CFBundleVersion"] as? String
        else { return nil }
        self.init(model: model, version: version, files: UpdateFiles(app: Bundle.main.bundleURL, bundleID: id)) { try await Self.latest(of: source) }
    }

    /// A development copy works in a folder of its own, but has the preferences of the real app.
    static func apply(to bundle: String?, environment: [String: String]) -> Bool {
        bundle != nil && (bundle != Brand.bundleID || environment["OPENCROSS_HOME"] == nil)
    }

    // MARK: Looking

    /// Looks now, and once a day while the app stays open. That fails silently: nobody has asked.
    func start() {
        guard clock == nil, !model.isLeaving else { return }
        // Of an update that ended with this start, or that was never finished.
        if work == nil { files.clean() }
        clock = Task { [weak self] in
            while !Task.isCancelled {
                await self?.lookByItself()
                try? await Task.sleep(for: .seconds(86_400))
            }
        }
    }

    private func lookByItself() async {
        if work == nil, window?.isShown != true { begin { await $0.look() } }
        await work?.value
        // Never over something else. Twice, because one question can follow another.
        var calm = 0
        while available != nil, !wasShown, calm < 2 {
            guard (try? await Task.sleep(for: .seconds(0.5))) != nil else { return }
            calm = NSApp.isActive && model.isAtRest && !UpdateWindow.isAnotherOpen ? calm + 1 : 0
        }
        if available != nil, !wasShown { show() }
    }

    /// Asked for by hand, so there is an answer in any case.
    func check() {
        guard !model.isLeaving else { return }
        if work?.isCancelled ?? true {
            stage = .looking
            begin { await $0.look() }
        }
        show()
    }

    private func show() {
        wasShown = true
        let window = window ?? UpdateWindow(self)
        self.window = window
        window.show()
    }

    /// What was called off before may still have something to put away.
    private func begin(_ step: @escaping @MainActor (Updates) async -> Void) {
        turn += 1
        work = Task { [turn, last = work] in
            await last?.value
            if !Task.isCancelled { await step(self) }
            if turn == self.turn { work = nil }
        }
    }

    private func look() async {
        stage = .looking
        do {
            let release = try await latest()
            try Task.checkCancellation()
            available = Version.isNewer(release.version, than: version) ? release : nil
            stage = available.map(Stage.offered) ?? .upToDate
        } catch {
            fail(error)
        }
    }

    private static func latest(of source: ReleaseSource) async throws -> Release {
        let data: Data
        do {
            let response: URLResponse
            (data, response) = try await session.data(from: source.latest)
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

    /// Also from the main window, where it can be pressed while the update is already on its way: then its window says how far it is.
    func install(_ release: Release) {
        guard !model.isLeaving else { return }
        if !isInstalling {
            work?.cancel()
            stage = .downloading(0)
            begin { await $0.put(release) }
        }
        show()
    }

    private var isInstalling: Bool {
        guard let work, !work.isCancelled else { return false }
        return switch stage {
        case .downloading, .checking, .waiting: true
        case .looking, .upToDate, .offered, .failed: false
        }
    }

    /// The window is closed. A download is called off with it. A look goes on for the main window, and so does an update that waits.
    func dismissed() {
        switch stage {
        case .downloading, .checking: work?.cancel()
        case .looking, .upToDate, .offered, .waiting, .failed: break
        }
    }

    func close() { window?.close() }

    /// Also one that waits.
    func callOff() {
        if stage != .looking { work?.cancel() }
        close()
    }

    /// Before everything of ours is removed. When this returns, nothing is written any more.
    func end() async {
        clock?.cancel()
        clock = nil
        let last = work
        last?.cancel()
        close()
        window = nil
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
            try Task.checkCancellation()
            while model.isInUse {
                stage = .waiting(model.inUse)
                show()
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
            show()
        }
    }
}

extension AppModel {
    /// Nothing is open or being done that a window would get in the way of. A program that runs does not count.
    var isAtRest: Bool {
        guard sheet == nil, failure == nil, removal == nil, !isChoosing, !isSettingsOpen, inspection == nil, callsUnderWay == 0,
            runningJobs.isEmpty, !library.programs.contains(where: { asShown($0).state == .starting })
        else { return false }
        return switch screen {
        case .empty, .library, .setupFailed: true
        // A newer version may be what helps. Of two open copies, this one is about to end.
        case .cannotStart(let message): message.code != "already-running"
        case .moveToApplications, .starting, .welcome, .settingUp, .leaving: false
        }
    }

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

/// At the foot of every page, where there is room in the smallest window as well. It stays until the update is installed.
struct NewVersionBar: View {
    @Environment(Updates.self) private var updates: Updates?

    var body: some View {
        if let updates, let release = updates.available {
            VStack(spacing: 0) {
                Divider()
                HStack(spacing: 10) {
                    Image(systemName: "arrow.down.circle.fill").imageScale(.large).foregroundStyle(.tint).accessibilityHidden(true)
                    Text(Strings.Update.offered(release.version)).lineLimit(2).fixedSize(horizontal: false, vertical: true)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    Button(Strings.Update.install) { updates.install(release) }.buttonStyle(.bordered).buttonBorderShape(.capsule).fixedSize()
                }
                .padding(.horizontal, 20).padding(.vertical, 10)
            }
            .background(Color(nsColor: .windowBackgroundColor))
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
