import CoreBindings

/// All words of the interface. Each area adds its own part in its folder: `Shell/Strings+Shell.swift` and so on.
/// Error wording comes from the core, ready to show.
enum Strings {
    enum Common {
        static let cancel = "Cancel"
        static let done = "Done"
        static let ok = "OK"
        static let close = "Close"
        static let open = "Open"
        static let stop = "Stop"
        static let remove = "Remove"
        static let show = "Show"
        static let showInFinder = "Show in Finder"
        static let showDetails = "Show Details"
        static let learnMore = "Learn More"
        static let addSteam = "Add Steam"
        static let restartNow = "Restart Now"
        static let today = "Today"
        static let yesterday = "Yesterday"
        static let somethingWentWrong = "Something went wrong"
        static func quoted(_ name: String) -> String { "“\(name)”" }
        /// All by name, or the first ones and how many more there are. The same on every Mac: the system's own lists follow the
        /// region, and the words around them do not.
        static func list(_ names: [String], upTo most: Int = .max) -> String {
            let hidden = names.count > most ? names.count - most + 1 : 0
            let all = names.dropLast(hidden) + (hidden > 0 ? ["\(hidden) more"] : [])
            guard let last = all.last, all.count > 1 else { return all.first ?? "" }
            return "\(all.dropLast().joined(separator: ", ")) and \(last)"
        }
    }

    static func title(of action: UiAction) -> String {
        switch action {
        case .retry: "Try Again"
        case .showInstaller: "Show the Installer"
        case .chooseProgram: "Choose the Program…"
        case .tryFix: "\(Program.tryAFix)…"
        case .stopAndContinue: "Stop and Continue"
        case .addFolder: "Use the Folder"
        case .openCopy: "Open a Copy"
        case .useLocalFile: "Choose the File…"
        case .removeProgram: "Delete…"
        case .showLog: "Show Log"
        case .copyReport: "Copy Report…"
        case .dismiss: "Dismiss"
        case .stop: Common.stop
        case .addFile: "Add the Missing File…"
        case .chooseFile: Panel.choose
        case .runSetupFiles: "Run Set-up Files…"
        case .updateMac: "Open Software Update"
        case .keepWaiting: "Keep Waiting"
        case .openAgain: "Open Again"
        }
    }

    /// Words the model itself needs: panels, notifications and announcements.
    enum Model {
        /// Nil: whatever can be added.
        static func chooseProgram(_ kind: AddKind?) -> String {
            switch kind {
            case nil: "Choose a Windows program, installer, disc image, archive or folder."
            case .folder: "Choose the whole folder of a Windows program."
            case .archive: "Choose an archive with a Windows program in it."
            case .installer: "Choose a Windows program, installer or disc image."
            }
        }
        static func chooseAddition(for program: String) -> String { "Choose files, an update or an installer for \(program)." }
        static func chooseMissing(_ files: [String]) -> String {
            files.count == 1 ? "Choose \(Common.quoted(files[0])), or the whole folder or archive." : "Choose the missing files, or the whole folder or archive."
        }
        static func chooseStartFile(_ program: String) -> String { "Choose the file that starts \(program)." }
        static let chooseAnother = "Choose Another…"
        static let addFile = "Add a File…"
        static let add = "Add"
        static let choose = "Choose"
        static let chooseEngine = "Choose the copy of the engine you saved, or the engine file."
        static let chooseSteamFolder = "Choose the folder that holds your Steam games."
        static let chooseExportFolder = "Choose where to save a copy of the engine."
        static let chooseInstaller = "Choose the file you downloaded."
        static let allowWriting = "Allow changes to files in this folder"
        static func chooseSharedFolder(_ program: String) -> String { "Choose a folder \(program) may use." }
        static func chooseDocument(_ program: String) -> String { "Choose a file to open with \(program)." }
        /// `program`: what it is done to.
        static func started(_ job: JobView, on program: String?) -> String {
            guard let program else { return "Installing \(job.title)" }
            return "\(program): \(Add.step(.queued, of: job))"
        }
        static func done(_ work: JobWork, on program: String) -> String { "\(program): \(Home.done(work).lowercased())" }
        static func ready(_ job: String) -> String { "\(job) is ready" }
        static func failed(_ job: String) -> String { "\(job) could not be installed" }
        static func restartTitle(_ program: String) -> String { "\(program) needs to restart" }
        /// The names of what closes, unless it is only the program itself.
        static func restartDetail(closing names: [String]?) -> String {
            "The change applies the next time it opens. "
                + (names.map(Program.closedFirst) ?? "Unsaved work in it will be lost if you restart it now.")
        }
        static let later = "Later"
        static func closeFirstTitle(_ program: String) -> String { "\(program) has to close first" }
        static let closeAndRetry = "Close and Try Again"
        static let noLog = UiMessage(
            code: "no-log", title: "There is no log yet", body: "A log is written each time the program opens.",
            actions: [.dismiss], detail: "", logPath: nil)
        static let readyBody = "It was added to your library."
    }
}
