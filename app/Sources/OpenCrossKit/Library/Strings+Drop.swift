import CoreBindings

extension Strings {
    /// While something is held over the window.
    enum Drop {
        static func words(_ action: DropAction) -> String {
            switch action {
            case .add(let files, let look): add(look, count: files.count)
            case .give(_, let program): "Add to \(program.name)"
            case .open(_, let program): "Open with \(program.name)"
            }
        }

        private static func add(_ look: DropLook?, count: Int) -> String {
            switch look {
            case .unusableFile: "\(Brand.name) can’t use this file"
            case .unusableFolder: "\(Brand.name) can’t use this folder"
            case _ where count > 1: "Add \(count) items"
            case .game: "Add this game"
            case .app: "Add this app"
            case .installer: "Run this installer"
            case .components: "Add these Windows components"
            case .unknown, nil: "Add this game or app"
            }
        }
    }
}
