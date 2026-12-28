import CoreBindings

/// One named picture of the interface: a library, and what the user has open.
struct DemoState: Sendable {
    enum Surface: Equatable { case window, settings, removal, help, acknowledgements
        case topic(HelpTopic), update(Updates.Stage) }

    let name: String
    var library = Demo.library()
    var surface = Surface.window
    var isTranslocated = false
    /// Why the core does not start.
    var startupFailure: UiMessage?
    /// The version that the app has found.
    var newVersion: Release?
    /// What a picture cannot get from the pointer.
    var style = CaptureStyle()
    /// Runs after the model has read the library. Setting `sheet` makes the picture that sheet.
    var prepare: @MainActor @Sendable (AppModel) -> Void = { _ in }

    static let all: [DemoState] = shell + helpTopics + libraryStates + add + program + pictures

    static func named(_ name: String) -> DemoState? { all.first { $0.name == name } }

    @MainActor func makeModel(pace: Duration = .milliseconds(250)) -> AppModel {
        let model = AppModel(
            core: DemoCore(library, pace: pace, startupFailure: startupFailure), desktop: DemoDesktop(), isTranslocated: isTranslocated)
        model.today = Demo.now
        return model
    }

    @MainActor func makeUpdates(for model: AppModel) -> Updates? { newVersion.map { Demo.updates(of: model, to: $0) } }
}
