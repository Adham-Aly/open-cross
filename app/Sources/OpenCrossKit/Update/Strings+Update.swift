extension Strings {
    /// That there is a new version, and what is new, is said by Sparkle's own windows.
    enum Update {
        static let check = "Check for Updates…"
        static let waitsTitle = "\(Brand.name) updates when nothing is running"
        /// `names`: empty when only a question is open.
        static func waitsDetail(_ names: [String]) -> String {
            let first = names.isEmpty ? "Finish what is open in \(Brand.name). Then" : "In use now: \(Common.list(names, upTo: 4)). When that has ended,"
            return "\(first) the update goes on and \(Brand.name) opens again by itself."
        }
        static let engine = "the part that runs Windows programs"

        static let notLooked = "\(Brand.name) could not look for updates"
        static let notDownloaded = "The update could not be downloaded"
        static let connection = "Check your internet connection, then try again."
        static let refused = "The update was not installed"
        static let notOurs = "What was downloaded is damaged or does not come from \(Brand.name). Nothing was changed."
        static let notInstalled = "The update could not be installed"
        static let nothingChanged = "\(Brand.name), your programs and your saves are as they were."
        static let moveDetail = "It cannot be updated where it is now. In Finder, move it to your Applications folder, then open it there."
    }
}
