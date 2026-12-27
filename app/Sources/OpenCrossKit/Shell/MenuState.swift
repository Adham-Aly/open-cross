import AppKit
import CoreBindings
import Observation

/// Which of our windows has the keyboard, as far as the menu bar cares.
enum WindowKind {
    case main
    /// A long text that can be searched.
    case text

    init?(id: String?) {
        switch id {
        case WindowID.main: self = .main
        case WindowID.acknowledgements: self = .text
        default: return nil
        }
    }
}

/// Follows the front window. `FocusedValue` would learn of a change only when that window is drawn the next time.
@MainActor @Observable final class FrontWindow: NSObject {
    private(set) var kind: WindowKind?

    override init() {
        super.init()
        let center = NotificationCenter.default
        center.addObserver(self, selector: #selector(becameKey), name: NSWindow.didBecomeKeyNotification, object: nil)
        center.addObserver(self, selector: #selector(resignedKey), name: NSWindow.didResignKeyNotification, object: nil)
    }

    @objc private func becameKey(_ note: Notification) { kind = Self.kind(of: note) }

    /// Between two windows the old one may report last.
    @objc private func resignedKey(_ note: Notification) {
        if kind == Self.kind(of: note) { kind = nil }
    }

    private static func kind(of note: Notification) -> WindowKind? {
        WindowKind(id: (note.object as? NSWindow)?.identifier?.rawValue)
    }
}

/// What the menu bar offers now.
@MainActor struct MenuState {
    let model: AppModel
    /// Nil for the Settings window, panels, and when no window is open.
    let window: WindowKind?

    /// The window waits for an answer; nothing else applies until then.
    private var isAsking: Bool { model.sheet != nil || model.failure != nil || model.isChoosing || model.removal != nil }

    var canOpenSettings: Bool { model.phase == .ready && !model.isTranslocated }

    /// Not only from the main window: it opens when a program is added.
    var canAdd: Bool { model.canAdd && !isAsking }
    /// Without programs the window shows it already.
    var canShowWhatToAdd: Bool { canAdd && model.screen == .library }
    var canAddSteam: Bool { canAdd && model.steam == nil }

    /// Commands act on the program selected in the main window, so they need it in front.
    var program: ProgramView? {
        window == .main && model.screen == .library && !isAsking ? model.selectedProgram : nil
    }
    func canRun(_ command: ProgramCommand) -> Bool { program.map { model.canRun(command, on: $0) } ?? false }

    var canFind: Bool {
        switch window {
        case .main: model.screen == .library && model.showsSearch && !isAsking
        case .text: true
        case nil: false
        }
    }

    var canToggleDetails: Bool { window == .main && model.screen == .library && model.sheet == nil }
}
