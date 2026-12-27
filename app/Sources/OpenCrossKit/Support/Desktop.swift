import Accessibility
import AppKit
import CoreBindings
import UniformTypeIdentifiers
@preconcurrency import UserNotifications

struct SharedFolder: Equatable, Sendable {
    let path: String
    let writable: Bool
}

/// The ways in which people have a program that they want to add.
enum AddKind: CaseIterable {
    case folder, archive, installer

    /// Endings of its files. Every one that the core can add belongs to a kind: discs hold installers, and the rest are archives.
    var endings: [String] {
        switch self {
        case .folder: []
        case .archive: supportedTypes().filter { !DraggedFile.programEndings.contains($0) }
        case .installer: supportedTypes().filter { DraggedFile.programEndings.contains($0) }
        }
    }
}

/// What the model asks of the Mac around it. Tests and demo mode use `DemoDesktop`.
@MainActor protocol Desktop: AnyObject {
    var isActive: Bool { get }
    func activate()
    /// Brings the copy of this app that is already open to the front.
    func activateOtherCopy()
    func quit()
    /// Files and folders that could hold a Windows program, of one kind or of all.
    func choosePrograms(_ kind: AddKind?, message: String) async -> [String]
    /// Files of every kind and folders.
    func chooseAnything(message: String) async -> [String]
    func chooseFile(message: String) async -> String?
    func chooseFileOrFolder(message: String) async -> String?
    /// Something Windows runs. The panel opens at `folder`.
    func chooseProgramFile(message: String, in folder: String?) async -> String?
    func chooseFolder(message: String) async -> String?
    func chooseSharedFolder(message: String) async -> SharedFolder?
    /// Selects it in Finder. Folders a Windows program can write to are only ever shown this way: opening one could follow a
    /// link the program planted, or start an app.
    func reveal(_ path: String)
    /// For our own log files.
    func openLog(_ path: String)
    /// Where macOS itself is updated.
    func openSoftwareUpdate()
    func copy(_ text: String)
    func notify(title: String, body: String)
    /// For VoiceOver.
    func announce(_ text: String)
    /// Told once in the life of the app: the original of what was added can go.
    var hasToldAboutCopies: Bool { get set }
    /// Deletes what the app itself remembers, such as the size of its window.
    func forgetPreferences() async
}

@MainActor final class SystemDesktop: Desktop {
    var isActive: Bool { NSApp.isActive }

    /// Set by the shell: a program can end badly while the window is closed.
    var showMainWindow: @MainActor () -> Void = {}

    func activate() {
        showMainWindow()
        NSApp.activate()
    }

    func activateOtherCopy() {
        guard let id = Bundle.main.bundleIdentifier else { return }
        NSRunningApplication.runningApplications(withBundleIdentifier: id).first { $0 != .current }?.activate()
    }

    /// Not at once: AppKit waits inside `terminate` until the core is closed, and a task that waits there would hold up the
    /// one that closes it.
    func quit() { RunLoop.main.perform { MainActor.assumeIsolated { NSApp.terminate(nil) } } }

    func choosePrograms(_ kind: AddKind?, message: String) async -> [String] {
        let panel = openPanel(message: message, prompt: Strings.Model.add)
        panel.canChooseFiles = kind != .folder
        panel.canChooseDirectories = kind == nil || kind == .folder
        panel.allowsMultipleSelection = true
        panel.allowedContentTypes = (kind?.endings ?? supportedTypes()).compactMap { UTType(filenameExtension: $0) }
        return await panel.begin() == .OK ? panel.urls.map(\.path) : []
    }

    func chooseAnything(message: String) async -> [String] {
        let panel = openPanel(message: message, prompt: Strings.Model.add)
        panel.canChooseDirectories = true
        panel.allowsMultipleSelection = true
        return await panel.begin() == .OK ? panel.urls.map(\.path) : []
    }

    func chooseFile(message: String) async -> String? {
        let panel = openPanel(message: message, prompt: Strings.Model.choose)
        return await panel.begin() == .OK ? panel.url?.path : nil
    }

    func chooseFileOrFolder(message: String) async -> String? {
        let panel = openPanel(message: message, prompt: Strings.Model.choose)
        panel.canChooseDirectories = true
        return await panel.begin() == .OK ? panel.url?.path : nil
    }

    func chooseProgramFile(message: String, in folder: String?) async -> String? {
        let panel = openPanel(message: message, prompt: Strings.Model.choose)
        panel.allowedContentTypes = ["exe", "bat", "cmd"].compactMap { UTType(filenameExtension: $0) }
        panel.directoryURL = folder.map { URL(filePath: $0, directoryHint: .isDirectory) }
        return await panel.begin() == .OK ? panel.url?.path : nil
    }

    func chooseFolder(message: String) async -> String? {
        let panel = folderPanel(message: message)
        return await panel.begin() == .OK ? panel.url?.path : nil
    }

    func chooseSharedFolder(message: String) async -> SharedFolder? {
        let panel = folderPanel(message: message)
        let writable = NSButton(checkboxWithTitle: Strings.Model.allowWriting, target: nil, action: nil)
        let accessory = NSStackView(views: [writable])
        accessory.edgeInsets = NSEdgeInsets(top: 12, left: 20, bottom: 12, right: 20)
        panel.accessoryView = accessory
        panel.isAccessoryViewDisclosed = true
        guard await panel.begin() == .OK, let path = panel.url?.path else { return nil }
        return SharedFolder(path: path, writable: writable.state == .on)
    }

    private func openPanel(message: String, prompt: String) -> NSOpenPanel {
        let panel = NSOpenPanel()
        panel.message = message
        panel.prompt = prompt
        return panel
    }

    private func folderPanel(message: String) -> NSOpenPanel {
        let panel = openPanel(message: message, prompt: Strings.Model.choose)
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.canCreateDirectories = true
        return panel
    }

    func reveal(_ path: String) { NSWorkspace.shared.activateFileViewerSelecting([URL(filePath: path)]) }
    func openLog(_ path: String) { NSWorkspace.shared.open(URL(filePath: path)) }

    func openSoftwareUpdate() {
        guard let settings = URL(string: "x-apple.systempreferences:com.apple.Software-Update-Settings.extension") else { return }
        NSWorkspace.shared.open(settings)
    }

    func copy(_ text: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
    }

    func notify(title: String, body: String) {
        // The notification service ends a process that is not in an app bundle.
        guard Bundle.main.bundleIdentifier != nil else { return }
        Task {
            let center = UNUserNotificationCenter.current()
            guard (try? await center.requestAuthorization(options: [.alert, .sound])) == true else { return }
            let content = UNMutableNotificationContent()
            content.title = title
            content.body = body
            // A notification that cannot be delivered is not worth an alert: the card shows the same state.
            try? await center.add(UNNotificationRequest(identifier: UUID().uuidString, content: content, trigger: nil))
        }
    }

    func announce(_ text: String) { AccessibilityNotification.Announcement(text).post() }

    var hasToldAboutCopies: Bool {
        get { UserDefaults.standard.bool(forKey: "hasToldAboutCopies") }
        set { UserDefaults.standard.set(newValue, forKey: "hasToldAboutCopies") }
    }

    /// The core knows whether they are ours to forget: a development copy shares those of the real app.
    func forgetPreferences() async { await Task.detached { CoreBindings.forgetPreferences() }.value }
}
