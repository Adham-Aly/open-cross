import Foundation

/// The program's entry point: the app, or one demo state as an app, a picture or a list of its controls.
public enum OpenCrossMain {
    @MainActor public static func run(arguments: [String]) {
        do {
            if arguments.contains("--demo") { try DemoIcon.prepare() }
            let options = try LaunchOptions(arguments: arguments)
            if let state = options.demo.flatMap(DemoState.named) {
                if options.snapshot != nil || options.accessibility {
                    OffscreenRun.start(state, options: options)
                }
                OpenCrossApp.makeModel = { state.makeModel() }
                OpenCrossApp.makeUpdates = { state.makeUpdates(for: $0) }
                OpenCrossApp.prepare = state.prepare
            }
            OpenCrossApp.main()
        } catch let error as LaunchOptions.Invalid {
            FileHandle.standardError.write(Data("\(error.reason)\n\(LaunchOptions.usage)\n".utf8))
            exit(64)
        } catch {
            FileHandle.standardError.write(Data("\(error)\n".utf8))
            exit(70)
        }
    }
}
