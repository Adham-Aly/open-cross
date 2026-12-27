import CoreBindings

extension Strings {
    enum LibraryPage {
        static func noResults(_ search: String) -> String { "No programs match \(Common.quoted(search))." }

        static let grid = "Programs"

        static func title(of command: ProgramCommand, on program: ProgramView) -> String {
            switch command {
            case .open where program.isGame: Home.play
            case .earlierSaves: EarlierSaves.command(program.earlierSaves)
            case .stop where program.isSteam: "Stop Steam and Its Games"
            default: title(of: command)
            }
        }

        static func title(of command: ProgramCommand) -> String {
            switch command {
            case .open: Common.open
            case .stop: Common.stop
            case .openFile: "Open File…"
            case .showFiles: "Show Files"
            case .tryFix: "\(Program.tryAFix)…"
            case .rename: "Rename…"
            case .addTo: "Add to This Program…"
            case .undoInstall: "Undo Last Install…"
            case .earlierSaves: EarlierSaves.command([])
            case .advanced: "Advanced…"
            case .hide: "Hide from Library"
            case .delete: "Delete…"
            }
        }

        static let nothingSelected = "Select a program to see its details."
        static let renameHint = "Renames it."
        static let closeMessage = "Close Message"
        static let highResolution = "High resolution"
        static let highResolutionDetail = "Sharper, but can slow games down."
        static func lastOpened(_ day: String) -> String { "Last opened \(day)" }
        static let restartNeeded = "Restart to use the changes."
        static let window = "Quitting and full screen"
        static func addMissing(_ count: Int) -> String { count == 1 ? Strings.title(of: .addFile) : "Add the Missing Files…" }
        static func dropMissing(_ count: Int) -> String { count == 1 ? "or drop it here" : "or drop them here" }
        static func moreFiles(_ count: Int) -> String { "and \(count) more" }
        static let addedFiles = "Added files"
        /// "fmod.dll and 2 more"
        static func added(_ titles: [String]) -> String {
            titles.count < 2 ? titles.first ?? "" : "\(titles[0]) and \(titles.count - 1) more"
        }
        static let setupFiles = "Set-up files"
        static func cameWith(_ count: UInt32) -> String { count == 1 ? "1 came with it" : "\(count) came with it" }
        static let run = "Run…"
        static let removeAdded = "Remove…"
        static let mainFile = "Main program"
        static let change = "Change…"
        static let nextTime = "Applies the next time it opens."
        static let folders = "Folders"
        static let noFolders = "This program can only see its own files."
        static func access(_ letter: String, writable: Bool) -> String { "Drive \(letter) · \(writable ? "Read and write" : "Read only")" }
        static let addFolder = "Add a Folder…"
        static func removeFolder(_ name: String) -> String { "Remove \(name)" }
        static let filesAndSaves = "Files and saves"
        static func title(of place: PlaceKind, isGame: Bool) -> String {
            switch place {
            case .appData: isGame ? "Saves" : "Saved data"
            case .files: files
            case .ownFolder: isGame ? "Game files" : "Program files"
            case .allUsers: "Shared data"
            case .registry: "Settings"
            case .steamGames: steamGames
            case .elsewhere: "Other files"
            }
        }
        static let files = "Documents"
        static let steamGames = "Games"
        static let macApp = "Mac app"
        static let more = "More from this program"
        static let otherFile = "Another File…"
        static let keptByWindows = "Kept by Windows"
        static func showAll(_ count: Int) -> String { "Show All \(count)" }
        static let showInLibrary = "Show in Library"
    }
}
