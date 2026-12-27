import AppKit
import CoreBindings

/// "Stop installing?", asked when the app is quit while something is being installed.
struct QuitQuestion: Equatable {
    let title: String
    let detail: String
    let keep: String

    /// Nil when nothing runs that quitting would stop.
    init?(stopping jobs: [JobView]) {
        let installs = jobs.filter { $0.kind != .setup }
        keep = installs.isEmpty ? Strings.Shell.continueSetup : Strings.Shell.keepInstalling
        detail = installs.isEmpty ? Strings.Shell.quitSetupDetail : Strings.Shell.quitDetail
        switch installs.count {
        case 0:
            guard !jobs.isEmpty else { return nil }
            title = Strings.Shell.quitSetupTitle
        case 1: title = Strings.Shell.quitTitle(installs[0].title)
        default: title = Strings.Shell.quitTitle(count: installs.count)
        }
    }

    @MainActor func makeAlert() -> NSAlert {
        let alert = NSAlert()
        alert.messageText = title
        alert.informativeText = detail
        let keeps = alert.addButton(withTitle: keep)
        alert.addButton(withTitle: Strings.Shell.stopAndQuit).hasDestructiveAction = true
        // A button has one key only, so an invisible one takes Escape.
        let escape = NSButton(title: "", target: keeps, action: #selector(NSButton.performClick))
        escape.keyEquivalent = "\u{1b}"
        escape.isTransparent = true
        escape.frame = .zero
        escape.refusesFirstResponder = true
        escape.setAccessibilityElement(false)
        alert.window.contentView?.addSubview(escape)
        return alert
    }

    /// Over all windows, because the main one may be closed or show a sheet. True: stop and quit.
    @MainActor func ask() -> Bool {
        // Quit can come from the Dock while another app is in front.
        NSApp.activate()
        return makeAlert().runModal() == .alertSecondButtonReturn
    }
}
