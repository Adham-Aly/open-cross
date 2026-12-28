import AppKit
import UserNotifications

/// What SwiftUI has no word for: opened files, the Dock icon, clicked notifications and the way out.
@MainActor final class AppDelegate: NSObject, NSApplicationDelegate {
    var model: AppModel?
    /// Nil in most demo states and in copies that must not update themselves.
    var updates: Updates?
    /// Runs once the library is read.
    var prepare: @MainActor (AppModel) -> Void = { _ in }
    /// Opens the main window or brings it forward. The window itself hands this over, because only a view can open one.
    var openMainWindow: @MainActor () -> Void = {}
    /// Asks before running jobs are stopped. Yes means: stop them.
    var ask: @MainActor (QuitQuestion) -> Bool = { $0.ask() }
    /// Putting an installation back takes a while, and there is nothing left to do in the windows.
    var hideWindows: @MainActor () -> Void = { NSApp.windows.forEach { $0.orderOut(nil) } }
    var reply: @MainActor () -> Void = { NSApp.reply(toApplicationShouldTerminate: true) }
    /// How long the core may take to put everything back. What it leaves undone, it does at the next start.
    var patience = Duration.seconds(30)

    let front = FrontWindow()
    private let dock = DockProgress()
    private var isEnding = false

    // MARK: Start

    func applicationWillFinishLaunching(_ notification: Notification) {
        NSWindow.allowsAutomaticWindowTabbing = false
        // The notification service ends a process that is not in an app bundle.
        if Bundle.main.bundleIdentifier != nil { UNUserNotificationCenter.current().delegate = self }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        guard let model else { return }
        dock.follow(model)
        Task {
            await model.start()
            prepare(model)
            // Also when the start has failed: a newer version may be what helps.
            if !model.isTranslocated { updates?.start() }
        }
    }

    // MARK: Opened again, or with files

    /// Files can arrive before the start is over; the model keeps them until it can show them.
    func application(_ application: NSApplication, open urls: [URL]) {
        model?.add(urls.filter(\.isFileURL).map(\.path))
        showMainWindow()
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
        if !hasVisibleWindows { showMainWindow() }
        return hasVisibleWindows
    }

    func showMainWindow() {
        openMainWindow()
        for window in NSApp.windows where window.isMiniaturized && window.identifier?.rawValue == WindowID.main {
            window.deminiaturize(nil)
        }
    }

    // MARK: End

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        // A second Quit while the first one waits changes nothing.
        guard !isEnding else { return .terminateCancel }
        guard let model else { return .terminateNow }
        // After the removal there is nothing left that could be stopped.
        if !model.isLeaving, let question = QuitQuestion(stopping: model.awaitedJobs), !ask(question) { return .terminateCancel }
        isEnding = true
        hideWindows()
        end(model)
        return .terminateLater
    }

    private func end(_ model: AppModel) {
        var hasReplied = false
        func finish() {
            guard !hasReplied else { return }
            hasReplied = true
            Task {
                // Last, because the windows note their sizes until they are closed. It takes some seconds, which the patience is not about.
                if case .done = model.removal { await model.desktop.forgetPreferences() }
                reply()
            }
        }
        let timeout = Task {
            guard (try? await Task.sleep(for: patience)) != nil else { return }
            finish()
        }
        Task {
            await model.close()
            timeout.cancel()
            finish()
        }
    }
}

extension AppDelegate: UNUserNotificationCenterDelegate {
    /// A click on "Paint is ready" leads to Paint, even when the window was closed.
    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse, withCompletionHandler done: @escaping () -> Void
    ) {
        Task { @MainActor in showMainWindow() }
        done()
    }
}
