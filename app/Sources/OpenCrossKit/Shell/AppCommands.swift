import AppKit
import CoreBindings
import SwiftUI

/// The menu bar. Items that do not apply are off.
///
/// The items are views of their own: those follow the model and the front window, which `Commands` itself does not promise.
struct AppCommands: Commands {
    let model: AppModel
    let front: FrontWindow
    let updates: Updates?

    var body: some Commands {
        CommandGroup(replacing: .appInfo) { AboutItem(model: model) }
        CommandGroup(after: .appInfo) { UpdateItem(model: model, updates: updates) }
        CommandGroup(replacing: .appSettings) { SettingsItem(model: model) }
        CommandGroup(replacing: .newItem) { AddItems(model: model) }
        CommandGroup(replacing: .textEditing) { FindItem(model: model, front: front) }
        CommandMenu(Strings.Shell.program) { ProgramItems(model: model, front: front) }
        CommandGroup(before: .toolbar) { DetailsItem(model: model, front: front) }
        CommandGroup(replacing: .help) { HelpItems(model: model) }
    }
}

private struct AboutItem: View {
    let model: AppModel

    var body: some View {
        Button(Strings.Shell.about) {
            var options: [NSApplication.AboutPanelOptionKey: Any] = [.applicationName: Brand.name, .applicationVersion: Brand.version]
            // The build number is the same as the version. The panel would show both.
            options[.version] = ""
            if case .ready(let version) = model.library.engine {
                options[.credits] = NSAttributedString(
                    string: Strings.Shell.aboutEngine(version),
                    attributes: [
                        .font: NSFont.preferredFont(forTextStyle: .subheadline), .foregroundColor: NSColor.secondaryLabelColor,
                        .paragraphStyle: centred,
                    ])
            }
            NSApp.orderFrontStandardAboutPanel(options: options)
        }
    }

    private var centred: NSParagraphStyle {
        let style = NSMutableParagraphStyle()
        style.alignment = .center
        return style
    }
}

private struct SettingsItem: View {
    let model: AppModel
    @Environment(\.openSettings) private var openSettings

    var body: some View {
        Button(Strings.Shell.settingsItem) { openSettings() }
            .keyboardShortcut(",")
            .disabled(!MenuState(model: model, window: nil).canOpenSettings)
    }
}

private struct AddItems: View {
    let model: AppModel
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        let state = MenuState(model: model, window: nil)
        Button(Strings.Shell.addProgram) { add { await model.chooseProgramsToAdd() } }
            .keyboardShortcut("o").disabled(!state.canAdd)
        Button(Strings.Common.addSteam) { add { await model.addSteam() } }.disabled(!state.canAddSteam)
    }

    /// What comes next is a sheet or a card of the main window, which may be closed.
    private func add(_ action: @escaping @MainActor () async -> Void) {
        openWindow(id: WindowID.main)
        Task { await action() }
    }
}

private struct FindItem: View {
    let model: AppModel
    let front: FrontWindow

    var body: some View {
        Button(Strings.Shell.find) {
            if front.kind == .main {
                model.isSearching = true
            } else {
                // A text view reads from the sender's tag what it is asked to do.
                let sender = NSMenuItem()
                sender.tag = NSTextFinder.Action.showFindInterface.rawValue
                NSApp.sendAction(#selector(NSResponder.performTextFinderAction), to: nil, from: sender)
            }
        }
        .keyboardShortcut("f").disabled(!MenuState(model: model, window: front.kind).canFind)
    }
}

private struct ProgramItems: View {
    let model: AppModel
    let front: FrontWindow

    var body: some View {
        item(.open).keyboardShortcut(.return, modifiers: [])
        item(.openFile).keyboardShortcut("o", modifiers: [.shift, .command])
        item(.stop).keyboardShortcut(".")
        Divider()
        item(.showFiles).keyboardShortcut("f", modifiers: [.shift, .command])
        item(.tryFix)
        Divider()
        item(.rename)
        item(.addTo)
        item(.undoInstall)
        // Only for some weeks after an update.
        if MenuState(model: model, window: front.kind).canRun(.earlierSaves) { item(.earlierSaves) }
        item(.advanced).keyboardShortcut("a", modifiers: [.option, .command])
        item(.hide)
        Divider()
        item(.delete).keyboardShortcut(.delete)
    }

    private func item(_ command: ProgramCommand) -> some View {
        let state = MenuState(model: model, window: front.kind)
        let title = state.program.map { Strings.LibraryPage.title(of: command, on: $0) } ?? Strings.LibraryPage.title(of: command)
        return Button(title) {
            if TextEditing.takesKey() { return }
            guard let program = state.program else { return }
            Task { await model.run(command, on: program) }
        }
        .disabled(!state.canRun(command))
    }
}

private struct DetailsItem: View {
    let model: AppModel
    let front: FrontWindow

    var body: some View {
        Button(model.showsDetails ? Strings.Shell.hideDetails : Strings.Common.showDetails) { model.showsDetails.toggle() }
            .keyboardShortcut("i", modifiers: [.option, .command])
            .disabled(!MenuState(model: model, window: front.kind).canToggleDetails)
    }
}

private struct HelpItems: View {
    let model: AppModel
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        Button(Strings.Panel.help) {
            openWindow(id: WindowID.main)
            model.showWhatToAdd()
        }
        .disabled(!MenuState(model: model, window: nil).canShowWhatToAdd)
        Button(Strings.Shell.howItWorks) { openWindow(id: WindowID.help) }.keyboardShortcut("?")
        Button(Strings.Shell.acknowledgements) { openWindow(id: WindowID.acknowledgements) }
    }
}

/// Return and ⌘⌫ mean something else while text is being edited, but the menu bar is asked first.
@MainActor enum TextEditing {
    static func takesKey() -> Bool {
        guard let event = NSApp.currentEvent, event.type == .keyDown else { return false }
        return takesKey(event, in: NSApp.keyWindow?.firstResponder)
    }

    static func takesKey(_ event: NSEvent, in responder: NSResponder?) -> Bool {
        guard let editor = responder as? NSTextView, editor.isEditable else { return false }
        editor.interpretKeyEvents([event])
        return true
    }
}
