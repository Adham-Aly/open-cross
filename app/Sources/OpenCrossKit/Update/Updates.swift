import AppKit
import CoreBindings
import Observation
import Sparkle
import SwiftUI

/// Looks once a day for a newer version of the app, and installs it when somebody says so. Sparkle does the work and shows its
/// own windows. The feed, the key and what is allowed are in Info.plist.
@MainActor final class Updates: NSObject, SPUUpdaterDelegate {
    private let model: AppModel
    private let feed: String
    private var updater: SPUUpdater?
    private var windows: UpdateWindows?

    /// Nil outside of an app bundle, and for a development copy.
    init?(model: AppModel) {
        guard Self.apply(to: Bundle.main.bundleIdentifier, environment: ProcessInfo.processInfo.environment),
            let feed = Bundle.main.object(forInfoDictionaryKey: "SUFeedURL") as? String
        else { return nil }
        self.model = model
        self.feed = feed
        super.init()
        model.beforeRemoval = { [weak self] in await self?.end() }
        model.afterRefusedRemoval = { [weak self] in self?.start() }
    }

    /// A development copy works in a folder of its own, but has the preferences of the real app, and Sparkle writes there.
    static func apply(to bundle: String?, environment: [String: String]) -> Bool {
        bundle != nil && (bundle != Brand.bundleID || environment["OPENCROSS_HOME"] == nil)
    }

    /// From now on it looks by itself. That fails silently: nobody has asked.
    func start() { _ = try? begin() }

    /// Asked for by hand, so there is an answer in any case.
    func check() {
        do {
            guard let updater = try begin() else { return }
            Task {
                // Sparkle drops a request while it still ends the last look or works out when the next one is due.
                let latest = ContinuousClock.now + .seconds(10)
                while !updater.canCheckForUpdates, ContinuousClock.now < latest { try? await Task.sleep(for: .milliseconds(50)) }
                guard !model.isLeaving else { return }
                updater.checkForUpdates()
            }
        } catch {
            UpdateAlert(error).ask()
        }
    }

    /// Made only now: in its first seconds Sparkle shows at once what it finds, later when the person comes back to the app.
    private func begin() throws -> SPUUpdater? {
        if let updater { return updater }
        // It writes preferences whenever it looks.
        guard !model.isLeaving else { return nil }
        let windows = UpdateWindows(model: model) { [weak self] in self?.check() }
        let new = SPUUpdater(hostBundle: .main, applicationBundle: .main, userDriver: windows, delegate: self)
        // Otherwise the request would tell the person's languages.
        new.httpHeaders = ["Accept-Language": "en"]
        try new.start()
        updater = new
        self.windows = windows
        return new
    }

    /// Before everything of ours is removed. When this returns, nothing is written any more, not even by a look that was under way.
    func end() async {
        // Released while it works, Sparkle goes on. A server that does not answer must not keep the removal waiting for ever.
        let latest = ContinuousClock.now + .seconds(90)
        while let updater, updater.sessionInProgress, ContinuousClock.now < latest {
            windows?.callOff()
            try? await Task.sleep(for: .milliseconds(50))
        }
        updater = nil
        windows = nil
    }

    /// Asked first, so a preference cannot lead somewhere else.
    func feedURLString(for updater: SPUUpdater) -> String? { feed }

    func updater(_ updater: SPUUpdater, didFinishUpdateCycleFor updateCheck: SPUUpdateCheck, error: (any Error)?) {
        windows?.finish()
    }
}

/// Sparkle's windows. One click is enough, and the app restarts only when nobody needs it.
@MainActor private final class UpdateWindows: SPUStandardUserDriver {
    private let model: AppModel
    private let tryAgain: @MainActor @Sendable () -> Void
    /// Ends what is going on now, where Sparkle has a way to do that. It is used once.
    private var cancel: (() -> Void)?
    private var isWaiting = false
    private var isDownloading = false

    init(model: AppModel, tryAgain: @escaping @MainActor @Sendable () -> Void) {
        self.model = model
        self.tryAgain = tryAgain
        super.init(hostBundle: .main, delegate: nil)
    }

    func callOff() {
        let cancel = cancel
        self.cancel = nil
        cancel?()
    }

    /// The look is over.
    func finish() { (cancel, isWaiting, isDownloading) = (nil, false, false) }

    override func showUserInitiatedUpdateCheck(cancellation: @escaping () -> Void) {
        cancel = cancellation
        super.showUserInitiatedUpdateCheck(cancellation: cancellation)
    }

    override func showUpdateFound(
        with item: SUAppcastItem, state: SPUUserUpdateState, reply: @escaping (SPUUserUpdateChoice) -> Void
    ) {
        var isOpen = true
        let answer = { [weak self] (choice: SPUUserUpdateChoice) in
            guard isOpen else { return }
            isOpen = false
            self?.cancel = nil
            reply(choice)
        }
        cancel = { answer(.dismiss) }
        super.showUpdateFound(with: item, state: state, reply: answer)
    }

    override func showDownloadInitiated(cancellation: @escaping () -> Void) {
        isDownloading = true
        cancel = cancellation
        super.showDownloadInitiated(cancellation: cancellation)
    }

    override func showDownloadDidStartExtractingUpdate() {
        cancel = nil
        super.showDownloadDidStartExtractingUpdate()
    }

    /// The new version is there and checked. Sparkle would ask a second time.
    override func showReady(toInstallAndRelaunch reply: @escaping (SPUUserUpdateChoice) -> Void) {
        // Whatever is not called off now is installed when the app quits. "Skip" is Sparkle's word for it at this point.
        cancel = { reply(.skip) }
        guard model.isInUse else { return install(reply) }
        // Its window would say all the time that the update is being unpacked.
        dismissUpdateInstallation()
        isWaiting = true
        Task {
            sayWhy()
            await model.untilNothingIsInUse()
            install(reply)
        }
    }

    private func install(_ reply: (SPUUserUpdateChoice) -> Void) {
        guard cancel != nil else { return }
        cancel = nil
        isWaiting = false
        reply(.install)
    }

    /// "Check for Updates…" while one is under way.
    override func showUpdateInFocus() {
        if isWaiting { sayWhy() } else { super.showUpdateInFocus() }
    }

    private func sayWhy() {
        guard model.isInUse else { return }
        let alert = NSAlert()
        alert.messageText = Strings.Update.waitsTitle
        alert.informativeText = Strings.Update.waitsDetail(model.inUse)
        NSApp.activate()
        alert.runModal()
    }

    override func showUpdaterError(_ error: any Error, acknowledgement: @escaping () -> Void) {
        cancel = nil
        dismissUpdateInstallation()
        let alert = UpdateAlert(error, isDownloading: isDownloading)
        // First, so that its installer ends while the person reads. A new look that still finds it fails.
        acknowledgement()
        // Not in a task: while the alert is open, Sparkle has to get its turn to end.
        RunLoop.main.perform { [tryAgain] in
            MainActor.assumeIsolated { if alert.ask() { tryAgain() } }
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

    func untilNothingIsInUse() async {
        // The change is told just before it is made, and this goes on after it.
        while isInUse {
            await withCheckedContinuation { changed in
                withObservationTracking { _ = isInUse } onChange: { changed.resume() }
            }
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
