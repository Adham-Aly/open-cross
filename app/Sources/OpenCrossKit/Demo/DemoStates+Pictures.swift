import CoreBindings

extension DemoState {
    /// What README.md shows. tools/pictures.sh draws them. Everything in them is invented.
    static let pictures: [DemoState] = [
        DemoState(name: "picture-library", library: Demo.library(shelf), style: CaptureStyle(hovered: Demo.rally.id)) {
            $0.selection = Demo.lantern.id
        },
        DemoState(name: "picture-add", library: Demo.library([])),
        DemoState(name: "picture-details", library: Demo.library(shelf.map(\.closed))) { $0.showDetails(of: Demo.lantern.id) },
        DemoState(
            name: "picture-mod", library: Demo.library(shelf.map(\.closed)), style: CaptureStyle(dropped: .give(["Night Stages.zip"], to: Demo.rally))
        ) { $0.selection = nil },
        DemoState(name: "picture-steam", library: Demo.library(Demo.steam(games: 4, isRunning: true) + [Demo.lantern, Demo.editor, Demo.rally, Demo.audio])) {
            $0.selection = "steam-0"
        },
    ]

    private static let shelf: [ProgramView] = {
        var open = Demo.lantern
        open.state = .running
        open.settings.highResolution = true
        return [open, Demo.editor, Demo.rally, Demo.audio, Demo.tide, Demo.moth, Demo.archive]
    }()
}

extension ProgramView {
    fileprivate var closed: ProgramView {
        var program = self
        program.state = .idle
        return program
    }
}
