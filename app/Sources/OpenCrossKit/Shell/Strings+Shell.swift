import CoreBindings

extension Strings {
    enum Shell {
        static let moveTitle = "Move \(Brand.name) to Applications"
        static let moveDetail = "Put it in your Applications folder, then open it again from there."
        static let starting = "Opening \(Brand.name)"
        static let getStarted = "Get Started"
        /// What "Save a Copy…" in Settings has made.
        /// A newer engine comes by itself, after macOS or this app was updated.
        static let updating = "Updating the part that runs Windows programs"
        static let updatingDetail = "You can use your programs meanwhile."
        static func updateFailed(_ why: UiMessage) -> String {
            "The part that runs Windows programs was not updated.\(why.body.isEmpty ? "" : " \(why.body)")"
        }
        static let useSavedCopy = "Use a Saved Copy of the Download…"
        static let quit = "Quit"

        /// The core names the parts of the preparation itself. The amounts of a download belong to this step, not to the whole.
        static func step(of job: JobView) -> String {
            switch job.phase {
            case .preparing where !job.detail.isEmpty: "\(job.detail)…"
            case .downloading where !job.detail.isEmpty: "Downloading \(job.detail)"
            default: Add.phase(job.phase)
            }
        }

        static let about = "About \(Brand.name)"
        static func aboutEngine(_ version: String) -> String { "\(engine) \(version)" }
        static let settingsItem = "Settings…"
        static let program = "Program"
        static let addProgram = "Add Program…"
        static let add = "Add"
        static let details = "Details"
        static let hideDetails = "Hide Details"
        static let find = "Find…"
        static let howItWorks = "How It Works"
        static let acknowledgements = "Acknowledgements"
        static let noAcknowledgements = "The license texts are missing from this copy of \(Brand.name)."

        static func quitTitle(_ job: String) -> String { "Stop installing \(Common.quoted(job))?" }
        static func quitTitle(count: Int) -> String { "Stop \(count) installations?" }
        static let quitDetail = "Everything is put back as it was."
        static let quitSetupTitle = "Stop setting up \(Brand.name)?"
        static let quitSetupDetail = "What was downloaded is kept, so you can continue later."
        static let keepInstalling = "Keep Installing"
        static let continueSetup = "Continue Setup"
        static let stopAndQuit = "Stop and Quit"

        static let engine = "Windows engine"
        static func engineVersion(_ version: String) -> String { "Version \(version)" }
        static let noEngine = "Not installed"
        static let saveCopy = "Save a Copy…"
        static let engineLicenses = "Engine Licenses"
        static let folders = "Folders"
        static let launchersFolder = "Mac apps folder"
        static let filesFolder = "Files folder"
        static let steamFolder = "Steam games folder"
        static let steamFolderDetail = "To change it, first move the games to the new folder in Finder."
        static let change = "Change…"
        static let storage = "Storage"
        static let downloads = "Downloads"
        static let downloadsDetail = "They are downloaded again when needed."
        static let deleteDownloads = "Delete Downloads"
        static let uninstall = "Uninstall"
        static let removeData = "Delete \(Brand.name)’s Data…"
        static let removeDataDetail = "Do this before you move \(Brand.name) to the Trash."

        static let help: [(symbol: String, title: String, text: String)] = [
            (
                "macwindow", "What you can open",
                "Windows programs, installers, disc images, archives such as .zip and .7z, and folders. Drop them on the window or the Dock icon, or "
                    + "click Add. Many programs work, some do not. Those that need a Windows driver never will, and that "
                    + "includes some online games."
            ),
            ("macwindow.on.rectangle", LibraryPage.window, Help.text(of: .window)),
            (
                "lock.shield", "What is protected",
                "Each program runs shut off from the rest of your Mac. It can use its own files, the folders you add and parts of "
                    + "macOS itself. Everything else is refused: your other files, other programs’ files, and starting Mac apps."
            ),
            (
                "exclamationmark.shield", "What is not protected",
                "A program can use the internet and reach other devices in your network and servers on this Mac. It can read what "
                    + "you copy, and see which programs run and how they were started. It can read everything it saved itself, "
                    + "including passwords. This is not a virus scanner: only open programs you trust."
            ),
            (
                "folder", "Where your files are",
                "Each program’s documents, downloads, saved games and more are in the \(Brand.filesFolder) folder in your home folder. "
                    + "Deleting the program deletes them too. The warning before that offers a copy of the saves."
            ),
            (
                "square.grid.2x2", "Mac apps for your programs",
                "Every program also gets a Mac app. It is in the Applications folder of your home folder, inside "
                    + "\(Brand.launchersFolder). Open it from there or from Spotlight, or keep it in the Dock. It works on this Mac only."
            ),
        ]
    }

    /// Removing everything of ours.
    enum Removal {
        static let title = "Delete \(Brand.name)’s data?"
        static let measuring = "Looking at what there is…"
        static let goes = "This is deleted"
        static let stays = "This stays"
        static let goesToo = "This is deleted as well"

        static let staysAnyway = "This stays in any case"
        static let changed = "There is more to delete than was listed before. Nothing was deleted. Look at the list again."

        /// One line for everything of a kind.
        static func title(of kind: RemovalKind, _ count: Int) -> String {
            switch kind {
            case .program: count == 1 ? "1 program" : "\(count) programs"
            case .engine: "What runs Windows programs, downloads and logs"
            case .launchers, .movedLauncher: count == 1 ? "1 Mac app for a program" : "\(count) Mac apps for programs"
            case .olderSaves: "Older copies of saves"
            case .notKept: count == 1 ? "1 other file of programs" : "\(count) other files of programs"
            case .settings: "All settings of \(Brand.name)"
            case .caches: "Caches"
            case .crashReports: count == 1 ? "1 crash report" : "\(count) crash reports"
            case .files: "Documents and saves"
            case .leftFiles: "Documents and saves of deleted programs"
            case .steamGames: "Games installed by Steam"
            case .unknown: count == 1 ? "1 item that is not from \(Brand.name)" : "\(count) items that are not from \(Brand.name)"
            case .steamFolder: count == 1 ? "1 other Steam folder" : "\(count) other Steam folders"
            case .sharedCaches: "Graphics caches"
            }
        }
        /// `keepsFiles`: documents and saves stay.
        static func detail(of kind: RemovalKind, keepsFiles: Bool) -> String? {
            switch kind {
            case .olderSaves: keepsFiles ? "The present saves stay." : nil
            case .notKept: keepsFiles ? "They look like downloads or caches. All other present saves stay." : nil
            case .steamFolder: "It may be yours, or used by another copy of \(Brand.name)."
            case .sharedCaches: "Another app may use them as well."
            default: nil
            }
        }
        /// Of a program whose data is damaged. The core calls the folder so.
        static func recovered(withOlder: Bool) -> String {
            "Its data is damaged. Its saves\(withOlder ? " and their older copies" : "") stay in a folder named “Recovered”."
        }
        static func files(_ count: UInt32) -> String { count == 1 ? "1 file" : "\(count) files" }
        static let nameless = "Unknown program"
        // For VoiceOver
        static let isOpen = "expanded"
        static let isClosed = "collapsed"
        static let sizeNotKnown = "Size not known"
        static func atLeast(_ size: String) -> String { "\(size) or more" }
        static let deleteFiles = "Also delete documents, saved games and Steam games"
        static func deleteFilesDetail(_ size: String) -> String { "\(size). Everything is deleted only with this." }
        static let remove = "Delete Data"
        static let removeWithFiles = "Delete Data and All Saves"
        static let keepFiles = "Keep the Documents"
        static let someMayBeGone = "Some documents and saves may already be gone."
        static let someWereDeleted = "\(someMayBeGone) The others are still in their folders."

        static let removing = "Deleting \(Brand.name)’s data…"
        static let removingDetail = "This can take a minute."
        static let doneTitle = "\(Brand.name)’s data was deleted"
        static let doneDetail = "You can now move \(Brand.name) to the Trash."
        /// macOS keeps them for each app, and only a person can take them back.
        static let permissions = "Permissions, such as for the microphone, are in System Settings under Privacy & Security."
    }
}
