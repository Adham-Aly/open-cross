import SwiftUI

enum WindowID {
    static let main = "main"
    static let help = "help"
    static let acknowledgements = "acknowledgements"
}

struct OpenCrossApp: App {
    @NSApplicationDelegateAdaptor private var delegate: AppDelegate
    /// All three are set by `OpenCrossMain` for a demo state before the app starts, because SwiftUI creates this value itself.
    @MainActor static var makeModel: () -> AppModel = {
        AppModel(core: LiveCore(), desktop: SystemDesktop(), isTranslocated: Bundle.main.bundlePath.contains("/AppTranslocation/"))
    }
    @MainActor static var makeUpdates: (AppModel) -> Updates? = { Updates(model: $0) }
    @MainActor static var prepare: @MainActor (AppModel) -> Void = { _ in }
    @State private var model: AppModel

    init() {
        let model = Self.makeModel()
        model.showsDetails = Remembered.showsDetails
        _model = State(initialValue: model)
        delegate.model = model
        delegate.updates = Self.makeUpdates(model)
        delegate.prepare = Self.prepare
        (model.desktop as? SystemDesktop)?.showMainWindow = { [delegate] in delegate.showMainWindow() }
    }

    var body: some Scene {
        Window(Brand.name, id: WindowID.main) {
            MainWindow(delegate: delegate).environment(model).environment(delegate.updates)
        }
        .defaultSize(width: 860, height: 600)
        .windowResizability(.contentMinSize)
        // Even if it was closed when the app was quit: opening the app has to show something.
        .defaultLaunchBehavior(.presented)
        .commands { AppCommands(model: model, front: delegate.front, updates: delegate.updates) }

        Settings { SettingsPane().environment(model) }
            // Its own menu item would come on top of ours, which is off while there is nothing to set.
            .commandsRemoved()

        Window(Strings.Shell.howItWorks, id: WindowID.help) { HelpPage() }
            .windowResizability(.contentSize)
            .restorationBehavior(.disabled)
            .commandsRemoved()
        Window(Strings.Shell.acknowledgements, id: WindowID.acknowledgements) { AcknowledgementsPage() }
            .defaultSize(width: 760, height: 560)
            .restorationBehavior(.disabled)
            .commandsRemoved()
    }
}

/// The main window's content, tied to the app around it.
private struct MainWindow: View {
    @Environment(AppModel.self) private var model
    @Environment(\.openWindow) private var openWindow
    @Environment(\.appearsActive) private var appearsActive
    let delegate: AppDelegate

    var body: some View {
        RootView()
            .onAppear { delegate.openMainWindow = { [openWindow] in openWindow(id: WindowID.main) } }
            // Nothing is remembered once everything has been removed.
            .onChange(of: model.showsDetails) { if !model.isLeaving { Remembered.showsDetails = $1 } }
            .onChange(of: appearsActive, initial: true) { model.isInFront = $1 }
            .onReceive(NotificationCenter.default.publisher(for: .NSCalendarDayChanged).receive(on: RunLoop.main)) { _ in model.today = .now }
    }
}

/// Choices that outlast the app besides the window's size, which SwiftUI keeps.
@MainActor private enum Remembered {
    static var showsDetails: Bool {
        get { UserDefaults.standard.bool(forKey: "showsDetails") }
        set { UserDefaults.standard.set(newValue, forKey: "showsDetails") }
    }
}
