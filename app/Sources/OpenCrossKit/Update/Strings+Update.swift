extension Strings {
    enum Update {
        static let check = "Check for Updates…"
        static let window = "Software Update"
        static let looking = "Looking for updates…"
        static let upToDate = "\(Brand.name) is up to date"
        static let upToDateDetail = "You have the newest version, \(Brand.version)."

        static func offered(_ version: String) -> String { "\(Brand.name) \(version) is available" }
        static let offeredDetail = "You have \(Brand.version). Your programs and your saves stay as they are."
        static let install = "Install Update"
        static let later = "Remind Me Later"
        static let skip = "Skip This Version"

        static let downloading = "Downloading the update…"
        static let checking = "Checking the update…"
        static let waitsTitle = "\(Brand.name) updates when nothing is running"
        /// `names`: empty when only a question is open.
        static func waitsDetail(_ names: [String]) -> String {
            let first = names.isEmpty ? "Finish what is open in \(Brand.name). Then" : "In use now: \(Common.list(names, upTo: 4)). When that has ended,"
            return "\(first) the update goes on and \(Brand.name) opens again by itself."
        }
        static let engine = "the part that runs Windows programs"
        static let callOff = "Cancel Update"

        static let notLooked = "\(Brand.name) could not look for updates"
        static let notDownloaded = "The update could not be downloaded"
        static let connection = "Check your internet connection, then try again."
        static let unclear = "GitHub’s answer could not be read. Try again later."
        static let refused = "The update was not installed"
        static let notOurs = "What was downloaded is damaged or is not \(Brand.name). You still have the version you had."
        static func needsTitle(_ version: String) -> String { "The new version needs macOS \(version) or later" }
        static let needsDetail = "You still have the version you had. Update macOS first, then look for updates again."
        static let notInstalled = "The update could not be installed"
        static let nothingChanged = "\(Brand.name), your programs and your saves are as they were."
        static let notAllowed = "This account may not change \(Brand.name) in its folder. Look for updates in an account that manages this Mac."
        static let moveDetail = "It cannot be updated where it is now. In Finder, move it to your Applications folder, then open it there."
    }
}
